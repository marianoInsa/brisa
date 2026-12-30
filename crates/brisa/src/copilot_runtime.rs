//! Controlador interactivo de Modo Copiloto (`KB-016`, `KB-039`, `KB-044`).

use crate::autonomous_runtime::AutonomousRuntime;
use brisa_core::design::{
    export_design_to_repo, DesignPlanArtifact, HddPaths, HddProfile, HddWorkflow,
    SharedHddWriteGate, UseCasesArtifact,
};
use brisa_core::platform::ensure_private_dir;
use brisa_core::progress::{
    ProgressEnforcementMode, SharedProgressTracker, SharedProgressWriteGate, StepStatus,
};
use brisa_core::security::{ApprovalMode, Redactor, SecurityEngine, SessionNonce};
use brisa_core::session::{SessionEvent, SessionManager};
use brisa_core::tdd::{
    format_phase_note, PhaseKind, SharedTddWriteGate, TddConfig, TddEvent, TddSession,
};
use brisa_core::tools::{
    core_tool_specs, ToolContext, ToolExecutionResult, ToolExecutor, ToolInvocation,
};
use brisa_core::undo::{FileDeltaSnapshot, UndoQuotaConfig, UndoStore};
use brisa_llm::{
    synthesize_steering_tool_results, CacheCatalog, CancellationController, CanonicalMessage,
    CanonicalRequest, ContentBlock, LlmProvider, ProviderFamily, Role, SteeringDisposition,
    StopReason, StreamEvent, TokenUsage, ToolSpec,
};
use brisa_tui::{
    ActiveTab, CoreEvent, HddViewState, ProgressView, StepView, TurnMetrics, UiAction,
};
use serde_json::{json, Value};
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::{mpsc, watch};

pub struct CopilotConfig {
    pub workspace_root: PathBuf,
    pub brisa_data_dir: PathBuf,
    pub approval_mode: ApprovalMode,
    pub family: ProviderFamily,
    pub model: String,
    pub max_turns: u32,
    pub tdd_enabled: bool,
    pub tdd_review_red: bool,
}

pub struct CopilotController {
    pub workspace_root: PathBuf,
    pub brisa_data_dir: PathBuf,
    pub session_mgr: SessionManager,
    pub session_id: String,
    pub next_seq: u64,
    pub undo_store: UndoStore,
    pub redactor: Redactor,
    pub nonce: SessionNonce,
    pub hdd: HddWorkflow,
    pub hdd_paths: HddPaths,
    pub hdd_gate: SharedHddWriteGate,
    pub tdd_session: Option<TddSession>,
    pub tdd_config: TddConfig,
    pub tdd_gate: SharedTddWriteGate,
    pub tdd_explicitly_disabled: bool,
    pub tdd_cas_dir: PathBuf,
    pub progress: SharedProgressTracker,
    pub progress_strict_override: Option<bool>,
    pub executor: ToolExecutor,
    pub provider: Box<dyn LlmProvider>,
    pub family: ProviderFamily,
    pub model: String,
    pub max_turns: u32,
    pub req: CanonicalRequest,
    pub queued: VecDeque<String>,
    pub paused: bool,
    pub core_tx: mpsc::Sender<CoreEvent>,
    pub autonomous: AutonomousRuntime,
    pub attached_flow: Option<String>,
}

impl CopilotController {
    pub fn new(
        cfg: CopilotConfig,
        provider: Box<dyn LlmProvider>,
        redactor: Redactor,
        core_tx: mpsc::Sender<CoreEvent>,
    ) -> Result<Self, String> {
        let session_mgr =
            SessionManager::for_workspace(cfg.brisa_data_dir.clone(), &cfg.workspace_root)
                .map_err(|e| e.to_string())?;
        let session_id = session_mgr
            .create_session(
                format!("{:?}", cfg.family).to_ascii_lowercase().as_str(),
                &cfg.model,
                "Copiloto en vivo",
                &redactor,
            )
            .map_err(|e| e.to_string())?;
        let undo_store = UndoStore::for_workspace(
            &cfg.brisa_data_dir,
            &cfg.workspace_root,
            UndoQuotaConfig::default(),
        )?;
        let nonce = SessionNonce::generate().map_err(|e| e.to_string())?;
        let hdd = HddWorkflow::new("default", HddProfile::Fast);
        let hdd_paths = HddPaths::resolve(&cfg.brisa_data_dir, &cfg.workspace_root, "default")
            .map_err(|e| e.to_string())?;
        let hdd_gate = SharedHddWriteGate::new(hdd.profile, hdd.phase);

        let tdd_config = TddConfig {
            strict_review_red: cfg.tdd_review_red,
            ..Default::default()
        };
        let tdd_session = if cfg.tdd_enabled {
            Some(TddSession::new())
        } else {
            None
        };
        let tdd_gate = SharedTddWriteGate::new(tdd_session.clone(), tdd_config.clone());
        let tdd_cas_dir = cfg
            .brisa_data_dir
            .join("projects")
            .join(&session_mgr.repo_hash)
            .join("tdd")
            .join(&session_id)
            .join("cas");
        ensure_private_dir(&tdd_cas_dir).map_err(|e| e.to_string())?;

        let progress = SharedProgressTracker::new(ProgressEnforcementMode::Advisory, 1);

        let mut sec = SecurityEngine::new(
            cfg.approval_mode,
            cfg.workspace_root.clone(),
            Some(cfg.brisa_data_dir.clone()),
        );
        sec.add_write_gate(Arc::new(hdd_gate.clone()));
        sec.add_write_gate(Arc::new(tdd_gate.clone()));
        sec.add_write_gate(Arc::new(SharedProgressWriteGate::new(progress.clone())));
        let executor = ToolExecutor::new(
            ToolContext::new(sec, redactor.clone()).with_progress(progress.clone()),
        );

        // Catálogo fijo de 7 herramientas congelado por sesión (OPT-005).
        let tool_specs: Vec<ToolSpec> = core_tool_specs()
            .into_iter()
            .map(|s| ToolSpec {
                name: s.name,
                description: s.description,
                input_schema: s.input_schema,
            })
            .collect();

        let mut req = CanonicalRequest::new(
            &cfg.model,
            format!(
                "Eres Brisa, un agente de ingenieria en terminal. Nonce de contexto no confiable: <brisa_ctx_{}>. Mantén transparencia continua de progreso declarando y actualizando tus pasos con `update_steps`.",
                nonce.as_str()
            ),
        );
        req.tools = tool_specs;
        req.prompt_cache_key = Some(session_id.clone());

        let autonomous =
            AutonomousRuntime::new(cfg.workspace_root.clone(), cfg.brisa_data_dir.clone())?;

        Ok(Self {
            workspace_root: cfg.workspace_root,
            brisa_data_dir: cfg.brisa_data_dir,
            session_mgr,
            session_id,
            next_seq: 2,
            undo_store,
            redactor,
            nonce,
            hdd,
            hdd_paths,
            hdd_gate,
            tdd_session,
            tdd_config,
            tdd_gate,
            tdd_explicitly_disabled: false,
            tdd_cas_dir,
            progress,
            progress_strict_override: None,
            executor,
            provider,
            family: cfg.family,
            model: cfg.model,
            max_turns: cfg.max_turns,
            req,
            queued: VecDeque::new(),
            paused: false,
            core_tx,
            autonomous,
            attached_flow: None,
        })
    }

    pub async fn emit_initial_state(&self) {
        self.emit_hdd_update().await;
        self.emit_tdd_update().await;
        self.emit_progress_update(None).await;
    }

    pub async fn run_event_loop(
        &mut self,
        mut ui_rx: mpsc::Receiver<UiAction>,
    ) -> Result<(), String> {
        self.emit_initial_state().await;

        loop {
            if !self.paused {
                if let Some(next_prompt) = self.queued.pop_front() {
                    self.emit_queue_update().await;
                    if self.handle_slash_command(&next_prompt).await? {
                        continue;
                    }
                    if let Some(flow_id) = self.attached_flow.clone() {
                        match self
                            .autonomous
                            .resume_flow_from_copilot(&flow_id, &next_prompt, &self.core_tx)
                            .await
                        {
                            Ok(st) => {
                                if st.is_terminal() {
                                    self.attached_flow = None;
                                }
                            }
                            Err(e) => {
                                self.notice(&format!("error reanudando {flow_id}: {e}"))
                                    .await;
                            }
                        }
                        continue;
                    }
                    let keep_going = self.run_next_prompt(next_prompt, &mut ui_rx).await?;
                    if !keep_going {
                        break;
                    }
                    continue;
                }
            }

            // 0% CPU en reposo (OPT-004): espera bloqueante en canal async.
            let Some(action) = ui_rx.recv().await else {
                break;
            };
            match action {
                UiAction::Quit => break,
                UiAction::SubmitOrQueue(msg) => {
                    if !msg.trim().is_empty() {
                        self.queued.push_back(msg);
                        self.emit_queue_update().await;
                    }
                }
                UiAction::SteerImmediate(msg) => {
                    if !msg.trim().is_empty() {
                        self.queued.push_front(msg);
                        self.emit_queue_update().await;
                    }
                }
                UiAction::QueueRecovered(recovered) => {
                    if self.queued.back().map(String::as_str) == Some(recovered.as_str()) {
                        self.queued.pop_back();
                        self.emit_queue_update().await;
                    }
                }
                UiAction::TogglePause => {
                    self.paused = !self.paused;
                    let _ = self
                        .core_tx
                        .send(CoreEvent::PauseChanged {
                            paused: self.paused,
                        })
                        .await;
                }
                UiAction::CycleHddProfile => {
                    let next = self.hdd.profile.next_cycle();
                    self.set_hdd_profile(next).await;
                }
                UiAction::DispatchPlan => {
                    self.dispatch_to_autonomous(None).await;
                }
                UiAction::ApproveTddPrompt(approved) => {
                    self.resolve_tdd_hitl(approved).await;
                }
                UiAction::ToggleAutoLand => {
                    self.autonomous.toggle_auto_land(&self.core_tx).await;
                }
                UiAction::DrillDownFlow(flow_id) => {
                    self.attached_flow = Some(flow_id.clone());
                    let _ = self
                        .core_tx
                        .send(CoreEvent::TabChanged(ActiveTab::Copilot))
                        .await;
                    self.notice(&format!(
                        "Copiloto enganchado al flujo {flow_id} (escribe respuesta o /return para volver)."
                    ))
                    .await;
                }
                UiAction::DecideFlow { flow_id, approve } => {
                    let _ = self
                        .autonomous
                        .decide_flow(&flow_id, approve, &self.core_tx)
                        .await;
                }
                UiAction::SwitchTab(_)
                | UiAction::OpenModal(_)
                | UiAction::CloseModal
                | UiAction::ToggleActivityFilter
                | UiAction::SelectFlow(_) => {}
            }
        }

        self.autonomous.shutdown().await;
        self.executor.shutdown().await;
        Ok(())
    }

    pub async fn handle_slash_command(&mut self, input: &str) -> Result<bool, String> {
        let trimmed = input.trim();
        if !trimmed.starts_with('/') {
            return Ok(false);
        }

        let mut parts = trimmed.splitn(2, char::is_whitespace);
        let cmd = parts.next().unwrap_or("");
        let rest = parts.next().unwrap_or("").trim();

        match cmd {
            "/pause" => {
                self.paused = true;
                let _ = self
                    .core_tx
                    .send(CoreEvent::PauseChanged { paused: true })
                    .await;
                self.notice("Copiloto pausado.").await;
            }
            "/resume" => {
                self.paused = false;
                let _ = self
                    .core_tx
                    .send(CoreEvent::PauseChanged { paused: false })
                    .await;
                self.notice("Copiloto reanudado.").await;
            }
            "/undo" => match self.undo_store.undo(&self.workspace_root) {
                Ok(rep) => {
                    self.notice(&format!(
                        "/undo turno {}: {} archivo(s) revertido(s)",
                        rep.turn_id,
                        rep.restored_files.len()
                    ))
                    .await;
                }
                Err(e) => self.notice(&format!("error /undo: {e}")).await,
            },
            "/redo" => match self.undo_store.redo(&self.workspace_root) {
                Ok(rep) => {
                    self.notice(&format!(
                        "/redo turno {}: {} archivo(s) reaplicado(s)",
                        rep.turn_id,
                        rep.restored_files.len()
                    ))
                    .await;
                }
                Err(e) => self.notice(&format!("error /redo: {e}")).await,
            },
            "/restore" => {
                if let Ok(turn_id) = rest.parse::<u64>() {
                    match self.undo_store.restore(&self.workspace_root, turn_id) {
                        Ok(reps) => {
                            self.notice(&format!(
                                "/restore a turno {turn_id}: {} paso(s) aplicados",
                                reps.len()
                            ))
                            .await;
                        }
                        Err(e) => self.notice(&format!("error /restore: {e}")).await,
                    }
                } else {
                    self.notice("uso: /restore <turn_id>").await;
                }
            }
            "/hdd" => {
                if rest.is_empty() || rest == "status" {
                    self.notice(&format!(
                        "HDD perfil={} fase={} spec={}",
                        self.hdd.profile.label(),
                        self.hdd.phase.label(),
                        self.hdd.spec_hash.as_deref().unwrap_or("(sin sellar)")
                    ))
                    .await;
                } else if let Some(prof) = HddProfile::parse_str(rest) {
                    self.set_hdd_profile(prof).await;
                } else if let Some(reason) = rest.strip_prefix("backtrack") {
                    if let Err(e) = self.trigger_hdd_backtrack(reason.trim(), false).await {
                        self.notice(&format!("error backtrack: {e}")).await;
                    }
                } else if let Some(reason) = rest.strip_prefix("decide-no-build") {
                    match self.hdd.decide_no_build(reason.trim()) {
                        Ok(()) => {
                            self.hdd_gate.update(self.hdd.profile, self.hdd.phase);
                            self.emit_hdd_update().await;
                            self.notice("Flujo HDD cerrado como DECIDED_NO_BUILD.")
                                .await;
                        }
                        Err(e) => self.notice(&format!("error decide-no-build: {e}")).await,
                    }
                } else {
                    self.notice("uso: /hdd [fast|std|deep|status|backtrack <razon>]")
                        .await;
                }
            }
            "/inbox" => {
                if rest.is_empty() {
                    self.notice("uso: /inbox <idea>").await;
                } else {
                    match self.hdd.append_inbox(&self.hdd_paths, rest, &self.redactor) {
                        Ok(_) => {
                            self.emit_hdd_update().await;
                            self.notice("Idea guardada en hammock-inbox (fuera del repo).")
                                .await;
                        }
                        Err(e) => self.notice(&format!("error /inbox: {e}")).await,
                    }
                }
            }
            "/design" if rest == "export" => {
                match export_design_to_repo(&self.hdd_paths, &self.workspace_root, "default") {
                    Ok(dir) => {
                        self.notice(&format!("Diseno exportado a {}", dir.display()))
                            .await;
                    }
                    Err(e) => self.notice(&format!("error /design export: {e}")).await,
                }
            }
            "/dispatch" => {
                let arg = if rest.is_empty() {
                    None
                } else {
                    Some(rest.to_string())
                };
                self.dispatch_to_autonomous(arg).await;
            }
            "/return" => {
                self.attached_flow = None;
                let _ = self
                    .core_tx
                    .send(CoreEvent::TabChanged(ActiveTab::Autonomous))
                    .await;
                self.notice("Retorno al Panel Autonomo sin perdida de contexto.")
                    .await;
            }
            "/tdd" => {
                self.handle_tdd_slash(rest).await;
            }
            "/steps" => {
                self.handle_steps_slash(rest).await;
            }
            _ => return Ok(false),
        }

        Ok(true)
    }

    async fn handle_tdd_slash(&mut self, rest: &str) {
        let mut parts = rest.splitn(2, char::is_whitespace);
        let sub = parts.next().unwrap_or("");
        let arg = parts.next().unwrap_or("").trim();

        match sub {
            "on" | "" if self.tdd_session.is_none() => {
                self.tdd_explicitly_disabled = false;
                let ses = TddSession::new();
                self.tdd_session = Some(ses);
                self.tdd_gate.set_session(self.tdd_session.clone());
                self.inject_tdd_note(
                    PhaseKind::Red,
                    1,
                    "Motor TDD estricto activado en fase RED. Escribe y ejecuta primero un test que falle.",
                );
                self.emit_tdd_update().await;
                self.notice("Motor TDD activado [TDD: RED].").await;
            }
            "off" => {
                self.tdd_explicitly_disabled = true;
                self.tdd_session = None;
                self.tdd_gate.set_session(None);
                self.emit_tdd_update().await;
                self.notice("Motor TDD desactivado.").await;
            }
            "strict" => {
                self.tdd_config.strict_review_red = !self.tdd_config.strict_review_red;
                self.tdd_gate.set_config(self.tdd_config.clone());
                self.emit_tdd_update().await;
                self.notice(&format!(
                    "TDD strict_review_red = {}",
                    self.tdd_config.strict_review_red
                ))
                .await;
            }
            "approve" | "amend-approve" => {
                self.resolve_tdd_hitl(true).await;
            }
            "amend-reject" => {
                self.resolve_tdd_hitl(false).await;
            }
            "amend" => {
                let Some(ses) = self.tdd_session.take() else {
                    self.notice("TDD no esta activo.").await;
                    return;
                };
                let reason = if arg.is_empty() {
                    "enmienda solicitada por usuario".to_string()
                } else {
                    arg.to_string()
                };
                match ses.request_amendment(
                    reason.clone(),
                    reason,
                    self.tdd_config.max_amendments_per_cycle,
                ) {
                    Ok(next) => {
                        self.tdd_session = Some(next);
                        self.tdd_gate.set_session(self.tdd_session.clone());
                        self.emit_tdd_update().await;
                        self.notice("Enmienda TDD pendiente (/tdd approve o /tdd amend-reject).")
                            .await;
                    }
                    Err(e) => {
                        self.notice(&format!("error /tdd amend: {e}")).await;
                    }
                }
            }
            _ => {
                if let Some(ref ses) = self.tdd_session {
                    self.notice(&format!(
                        "TDD activo: fase={:?} strict={}",
                        ses.phase_kind(),
                        self.tdd_config.strict_review_red
                    ))
                    .await;
                } else {
                    self.notice("TDD inactivo (usa /tdd on).").await;
                }
            }
        }
    }

    pub async fn resolve_tdd_hitl(&mut self, approved: bool) {
        let Some(ses) = self.tdd_session.take() else {
            return;
        };
        let res = match ses {
            TddSession::AmendPending(_) => ses.resolve_amendment(approved),
            TddSession::Red(ref r) if r.awaiting_hitl_approval && approved => {
                ses.approve_red_lock()
            }
            other => Ok(other),
        };
        match res {
            Ok(next) => {
                let phase = next.phase_kind();
                self.tdd_session = Some(next);
                self.tdd_gate.set_session(self.tdd_session.clone());
                self.inject_tdd_note(
                    phase,
                    1,
                    if approved {
                        "Aprobacion humana TDD confirmada."
                    } else {
                        "Enmienda TDD rechazada; se mantiene bloqueo actual."
                    },
                );
                self.emit_tdd_update().await;
            }
            Err(e) => {
                self.notice(&format!("error aprobacion TDD: {e}")).await;
            }
        }
    }

    /// Acople HDD -> DEV (`DP-022`): activa TDD automáticamente en `Estándar`/`Profundo`.
    pub async fn enter_hdd_dev_phase(
        &mut self,
        plan: &DesignPlanArtifact,
        use_cases: &UseCasesArtifact,
    ) -> Result<(), String> {
        self.hdd
            .advance_to_dev(plan, use_cases)
            .map_err(|e| e.to_string())?;
        self.hdd_gate.update(self.hdd.profile, self.hdd.phase);
        if matches!(self.hdd.profile, HddProfile::Standard | HddProfile::Deep)
            && !self.tdd_explicitly_disabled
            && self.tdd_session.is_none()
        {
            self.tdd_session = Some(TddSession::new());
            self.tdd_gate.set_session(self.tdd_session.clone());
            self.inject_tdd_note(
                PhaseKind::Red,
                1,
                "TDD activado automaticamente al entrar en HDD DEV.",
            );
            self.emit_tdd_update().await;
        }
        self.emit_hdd_update().await;
        Ok(())
    }

    /// Acople HDD `BACKTRACK` (`KB-044`): limpia sesión TDD y CAS transitorio.
    pub async fn trigger_hdd_backtrack(
        &mut self,
        reason: &str,
        to_diagnose: bool,
    ) -> Result<(), String> {
        self.hdd
            .backtrack(reason, to_diagnose)
            .map_err(|e| e.to_string())?;
        self.hdd_gate.update(self.hdd.profile, self.hdd.phase);
        self.tdd_session = None;
        self.tdd_gate.set_session(None);
        if self.tdd_cas_dir.exists() {
            let _ = std::fs::remove_dir_all(&self.tdd_cas_dir);
            let _ = ensure_private_dir(&self.tdd_cas_dir);
        }
        self.emit_tdd_update().await;
        self.emit_hdd_update().await;
        self.notice("BACKTRACK HDD ejecutado: spec_hash invalidado y locks TDD limpiados.")
            .await;
        Ok(())
    }

    pub async fn run_next_prompt(
        &mut self,
        prompt: String,
        ui_rx: &mut mpsc::Receiver<UiAction>,
    ) -> Result<bool, String> {
        self.req
            .stable_messages
            .push(CanonicalMessage::user_text(&prompt));
        let _ = self.session_mgr.append_event(
            &self.session_id,
            self.next_seq,
            &SessionEvent::MessageAppended {
                role: "user".into(),
                content: prompt,
            },
            &self.redactor,
        );
        self.next_seq += 1;

        let _ = self
            .core_tx
            .send(CoreEvent::BusyChanged { busy: true })
            .await;

        let mut total_usage = TokenUsage::default();
        let mut requests = 0u32;
        let t0 = Instant::now();
        let mut should_continue = true;
        let mut progress_nudges = 0u8;

        for _turn in 0..self.max_turns {
            while self.paused {
                let Some(act) = ui_rx.recv().await else {
                    should_continue = false;
                    break;
                };
                match act {
                    UiAction::Quit => {
                        should_continue = false;
                        break;
                    }
                    UiAction::TogglePause => {
                        self.paused = false;
                        let _ = self
                            .core_tx
                            .send(CoreEvent::PauseChanged { paused: false })
                            .await;
                    }
                    UiAction::SubmitOrQueue(m) if !m.trim().is_empty() => {
                        self.queued.push_back(m);
                        self.emit_queue_update().await;
                    }
                    _ => {}
                }
            }
            if !should_continue {
                break;
            }

            requests += 1;
            let (tx, mut rx) = mpsc::channel(128);
            let (cancel_ctrl, cancel_sig) = CancellationController::new();
            let (steer_tx, mut steer_rx) = watch::channel(false);

            let mut text_out = String::new();
            let mut active_tools: BTreeMap<String, (String, String)> = BTreeMap::new();
            let mut tool_order: Vec<String> = Vec::new();
            let mut stop_reason = StopReason::EndTurn;
            let mut turn_usage = TokenUsage::default();
            let mut steered_msg: Option<String> = None;
            let mut stream_err: Option<String> = None;

            {
                let stream_fut = self.provider.stream(&self.req, tx, cancel_sig);
                tokio::pin!(stream_fut);
                let mut stream_done = false;
                let mut rx_open = true;

                while !(stream_done && !rx_open) {
                    tokio::select! {
                        biased;
                        maybe_ui = ui_rx.recv() => {
                            match maybe_ui {
                                Some(UiAction::Quit) => {
                                    cancel_ctrl.cancel();
                                    let _ = steer_tx.send(true);
                                    should_continue = false;
                                    break;
                                }
                                Some(UiAction::TogglePause) => {
                                    self.paused = !self.paused;
                                    let _ = self.core_tx.send(CoreEvent::PauseChanged { paused: self.paused }).await;
                                }
                                Some(UiAction::SubmitOrQueue(m)) => {
                                    if !m.trim().is_empty() {
                                        self.queued.push_back(m);
                                        let queued: Vec<String> = self.queued.iter().cloned().collect();
                                        let _ = self.core_tx.send(CoreEvent::QueueUpdated { queued }).await;
                                    }
                                }
                                Some(UiAction::SteerImmediate(msg)) if !msg.trim().is_empty() => {
                                    steered_msg = Some(msg);
                                    cancel_ctrl.cancel();
                                    let _ = steer_tx.send(true);
                                    break;
                                }
                                _ => {}
                            }
                        }
                        res = &mut stream_fut, if !stream_done => {
                            stream_done = true;
                            if let Err(e) = res {
                                stream_err = Some(e.to_string());
                                break;
                            }
                        }
                        maybe_ev = rx.recv(), if rx_open => {
                            match maybe_ev {
                                Some(Ok(StreamEvent::TextDelta(d))) => {
                                    text_out.push_str(&d);
                                    let _ = self.core_tx.send(CoreEvent::TextDelta { delta: d }).await;
                                }
                                Some(Ok(StreamEvent::ThinkingDelta { text, .. })) => {
                                    let _ = self.core_tx.send(CoreEvent::ReasoningDelta { delta: text }).await;
                                }
                                Some(Ok(StreamEvent::ToolUseStart { id, name })) => {
                                    tool_order.push(id.clone());
                                    active_tools.insert(id, (name.clone(), String::new()));
                                    let _ = self.core_tx.send(CoreEvent::ToolStatus { name, state: "starting".into() }).await;
                                }
                                Some(Ok(StreamEvent::ToolUseInputDelta { id, partial_json })) => {
                                    if let Some(entry) = active_tools.get_mut(&id) {
                                        entry.1.push_str(&partial_json);
                                    }
                                }
                                Some(Ok(StreamEvent::Usage(u))) => {
                                    turn_usage.input_tokens = turn_usage.input_tokens.max(u.input_tokens);
                                    turn_usage.output_tokens = turn_usage.output_tokens.max(u.output_tokens);
                                    turn_usage.cache_read_tokens = turn_usage.cache_read_tokens.max(u.cache_read_tokens);
                                    turn_usage.cache_write_tokens = turn_usage.cache_write_tokens.max(u.cache_write_tokens);
                                }
                                Some(Ok(StreamEvent::Done(reason))) => {
                                    stop_reason = reason;
                                }
                                Some(Ok(_)) => {}
                                Some(Err(e)) => {
                                    stream_err = Some(e.to_string());
                                    rx_open = false;
                                }
                                None => {
                                    rx_open = false;
                                }
                            }
                        }
                    }
                }
            }

            let had_stream_err = steered_msg.is_none() && stream_err.is_some();
            if steered_msg.is_none() {
                if let Some(err) = stream_err {
                    self.notice(&format!("error proveedor: {err}")).await;
                }
            }

            if !should_continue {
                break;
            }

            total_usage.input_tokens += turn_usage.input_tokens;
            total_usage.output_tokens += turn_usage.output_tokens;
            total_usage.cache_read_tokens += turn_usage.cache_read_tokens;
            total_usage.cache_write_tokens += turn_usage.cache_write_tokens;

            let mut assistant_blocks = Vec::new();
            if !text_out.is_empty() {
                assistant_blocks.push(ContentBlock::Text {
                    text: text_out.clone(),
                });
            }

            let mut invocations = Vec::new();
            for id in &tool_order {
                if let Some((name, raw_args)) = active_tools.get(id) {
                    let input_val: Value = if raw_args.trim().is_empty() {
                        json!({})
                    } else {
                        serde_json::from_str(raw_args).unwrap_or_else(|_| json!({}))
                    };
                    let input_map = input_val
                        .as_object()
                        .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
                        .unwrap_or_default();
                    assistant_blocks.push(ContentBlock::ToolUse {
                        id: id.clone(),
                        name: name.clone(),
                        input: input_map,
                    });
                    invocations.push(ToolInvocation {
                        id: id.clone(),
                        name: name.clone(),
                        input: input_val,
                    });
                }
            }

            if !assistant_blocks.is_empty() {
                self.req.stable_messages.push(CanonicalMessage {
                    role: Role::Assistant,
                    blocks: assistant_blocks,
                });
            }

            if let Some(steer_text) = steered_msg {
                let mut skipped_tools = 0usize;
                let moved_to_bg = Vec::new();
                if !invocations.is_empty() {
                    let interrupted: Vec<(String, SteeringDisposition)> = invocations
                        .iter()
                        .map(|i| (i.id.clone(), SteeringDisposition::Skipped))
                        .collect();
                    skipped_tools = interrupted.len();
                    let synthetic = synthesize_steering_tool_results(&interrupted);
                    self.req.stable_messages.push(synthetic);
                }
                let _ = moved_to_bg.len();
                self.req
                    .stable_messages
                    .push(CanonicalMessage::user_text(&steer_text));
                let _ = self
                    .core_tx
                    .send(CoreEvent::SteerApplied {
                        skipped_tools,
                        moved_to_bg,
                    })
                    .await;
                continue;
            }

            if invocations.is_empty() || stop_reason != StopReason::ToolUse {
                if !had_stream_err
                    && stop_reason == StopReason::EndTurn
                    && self.progress.unresolved_count() > 0
                    && progress_nudges == 0
                {
                    progress_nudges += 1;
                    let nudge = self
                        .progress
                        .snapshot()
                        .format_end_turn_nudge(self.nonce.as_str());
                    self.req
                        .stable_messages
                        .push(CanonicalMessage::user_text(nudge));
                    continue;
                }
                break;
            }

            let pre_snapshots = self.capture_before_snapshots(&invocations);
            let mut results: Vec<ToolExecutionResult> = Vec::with_capacity(invocations.len());
            let mut run_tests_verdicts = Vec::new();
            let mut ran_shell = false;
            let mut updated_steps = false;

            for inv in &invocations {
                if inv.name == "run_tests" {
                    let (ro_dirs, rw_dirs) = self.compute_tdd_sandbox_dirs();
                    let (res, verdict) = self
                        .executor
                        .execute_run_tests(inv, &ro_dirs, &rw_dirs)
                        .await;
                    if let Some(v) = verdict {
                        run_tests_verdicts.push(v);
                    }
                    results.push(res);
                } else {
                    if matches!(inv.name.as_str(), "bash" | "process") {
                        ran_shell = true;
                    }
                    let batch = self
                        .executor
                        .execute_batch_steerable(std::slice::from_ref(inv), &mut steer_rx)
                        .await;
                    if let Some(first) = batch.into_iter().next() {
                        if inv.name == "update_steps" && !first.is_error {
                            updated_steps = true;
                        }
                        results.push(first);
                    }
                }
            }

            self.record_after_snapshots(&pre_snapshots);

            let tool_blocks: Vec<ContentBlock> = results
                .iter()
                .map(|r| ContentBlock::ToolResult {
                    tool_use_id: r.tool_use_id.clone(),
                    content: r.content.clone(),
                    is_error: r.is_error,
                })
                .collect();
            self.req.stable_messages.push(CanonicalMessage {
                role: Role::Tool,
                blocks: tool_blocks,
            });

            if updated_steps {
                let chk = self.progress.snapshot();
                let sum = chk.summary();
                let _ = self.session_mgr.append_event(
                    &self.session_id,
                    self.next_seq,
                    &SessionEvent::StepsUpdated {
                        flow_id: None,
                        revision: sum.revision,
                        progress_pct: sum.progress_pct,
                        steps: chk.steps,
                    },
                    &self.redactor,
                );
                self.next_seq += 1;
                self.emit_progress_update(None).await;
            }
            if ran_shell {
                self.verify_tdd_after_shell().await;
            }
            for verdict in run_tests_verdicts {
                self.apply_tdd_verdict(verdict).await;
            }
        }

        let cache_hit_pct = (total_usage.cache_read_tokens * 100)
            .checked_div(total_usage.input_tokens)
            .unwrap_or(0)
            .min(100) as u8;
        let p = CacheCatalog::pricing_for(self.family, &self.model);
        let non_cached = total_usage
            .input_tokens
            .saturating_sub(total_usage.cache_read_tokens);
        let cost_usd = (non_cached as f64 * p.input_per_million_usd
            + total_usage.cache_read_tokens as f64 * p.cache_read_per_million_usd
            + total_usage.cache_write_tokens as f64 * p.cache_write_per_million_usd
            + total_usage.output_tokens as f64 * (p.input_per_million_usd * 4.0))
            / 1_000_000.0;

        let _ = self
            .core_tx
            .send(CoreEvent::TurnSummary(TurnMetrics {
                ctx_pct: 0,
                input_tokens: total_usage.input_tokens,
                output_tokens: total_usage.output_tokens,
                cache_read_tokens: total_usage.cache_read_tokens,
                cache_hit_pct,
                cost_usd,
                elapsed_ms: t0.elapsed().as_millis() as u64,
                requests,
            }))
            .await;
        let _ = self
            .core_tx
            .send(CoreEvent::BusyChanged { busy: false })
            .await;

        Ok(should_continue)
    }

    fn compute_tdd_sandbox_dirs(&self) -> (Vec<PathBuf>, Vec<PathBuf>) {
        let lock = match &self.tdd_session {
            Some(TddSession::Green(g)) => &g.lock,
            Some(TddSession::Refactor(r)) => &r.lock,
            _ => return (Vec::new(), Vec::new()),
        };
        let mut ro_set = std::collections::BTreeSet::new();
        for rel in lock.locked_files.keys() {
            let abs = self.workspace_root.join(rel);
            if let Some(parent) = abs.parent() {
                if parent != self.workspace_root && parent.exists() {
                    ro_set.insert(parent.to_path_buf());
                }
            }
        }
        let ro_dirs: Vec<PathBuf> = ro_set.into_iter().collect();
        let mut rw_dirs = vec![std::env::temp_dir()];
        let target_dir = self.workspace_root.join("target");
        if target_dir.exists() {
            rw_dirs.push(target_dir);
        }
        (ro_dirs, rw_dirs)
    }

    async fn verify_tdd_after_shell(&mut self) {
        let Some(ses) = self.tdd_session.take() else {
            return;
        };
        match ses.verify_after_shell(&self.workspace_root, &self.tdd_cas_dir, &self.tdd_config) {
            Ok((next, _violations, evt)) => {
                self.tdd_session = Some(next);
                self.tdd_gate.set_session(self.tdd_session.clone());
                if let Some(TddEvent::CircuitBreakerTripped { reason, .. }) = evt {
                    self.paused = true;
                    let _ = self
                        .core_tx
                        .send(CoreEvent::PauseChanged { paused: true })
                        .await;
                    self.notice(&reason).await;
                } else if let Some(TddEvent::TamperHealed { strikes, .. }) = evt {
                    self.notice(&format!("TDD auto-curacion aplicada (strike {strikes})"))
                        .await;
                }
                self.emit_tdd_update().await;
            }
            Err(e) => {
                self.notice(&format!("error TDD post-shell: {e}")).await;
            }
        }
    }

    async fn apply_tdd_verdict(&mut self, verdict: brisa_core::tdd::TestRunVerdict) {
        let Some(ses) = self.tdd_session.take() else {
            return;
        };
        match ses.on_test_run(
            verdict,
            &self.workspace_root,
            &self.tdd_cas_dir,
            &self.tdd_config,
        ) {
            Ok((next, evt)) => {
                self.tdd_session = Some(next);
                self.tdd_gate.set_session(self.tdd_session.clone());
                if let Some(TddEvent::PhaseChanged { cycle, phase }) = evt {
                    self.inject_tdd_note(
                        phase,
                        cycle,
                        &format!("Transicion TDD determinista completada -> {phase:?}."),
                    );
                } else if let Some(TddEvent::StubModeEnabled { reason }) = evt {
                    self.inject_tdd_note(PhaseKind::RedStub, 1, &reason);
                } else if let Some(TddEvent::AwaitingRedApproval { failed }) = evt {
                    self.notice(&format!(
                        "TDD strict: {failed} test(s) fallando listos; ejecuta /tdd approve"
                    ))
                    .await;
                }
                self.emit_tdd_update().await;
            }
            Err(e) => {
                self.notice(&format!("TDD rechazo transicion: {e}")).await;
            }
        }
    }

    fn capture_before_snapshots(
        &self,
        invocations: &[ToolInvocation],
    ) -> Vec<(String, brisa_core::undo::FileSnapshot)> {
        let mut out = Vec::new();
        for inv in invocations {
            if matches!(inv.name.as_str(), "write_file" | "edit_file") {
                if let Some(path) = inv.input.get("path").and_then(Value::as_str) {
                    if let Ok((snap, _)) = self
                        .undo_store
                        .read_workspace_snapshot(&self.workspace_root, Path::new(path))
                    {
                        out.push((path.to_string(), snap));
                    }
                }
            }
        }
        out
    }

    fn record_after_snapshots(&self, before: &[(String, brisa_core::undo::FileSnapshot)]) {
        if before.is_empty() {
            return;
        }
        let mut deltas = Vec::new();
        for (path, bef) in before {
            if let Ok((aft, _)) = self
                .undo_store
                .read_workspace_snapshot(&self.workspace_root, Path::new(path))
            {
                if bef != &aft {
                    deltas.push(FileDeltaSnapshot {
                        rel_path: path.clone(),
                        before: bef.clone(),
                        after: aft,
                    });
                }
            }
        }
        if !deltas.is_empty() {
            let _ = self.undo_store.record_turn("copilot_turn", deltas);
        }
    }

    fn inject_tdd_note(&mut self, phase: PhaseKind, cycle: u32, detail: &str) {
        let note = format_phase_note(self.nonce.as_str(), phase, cycle, detail);
        self.req
            .stable_messages
            .push(CanonicalMessage::user_text(note));
    }

    async fn set_hdd_profile(&mut self, prof: HddProfile) {
        self.hdd.profile = prof;
        self.hdd_gate.update(self.hdd.profile, self.hdd.phase);
        if self.progress_strict_override.is_none() {
            let mode = match prof {
                HddProfile::Fast => ProgressEnforcementMode::Advisory,
                HddProfile::Standard | HddProfile::Deep => ProgressEnforcementMode::Strict,
            };
            self.progress.set_enforcement(mode);
        }
        self.emit_hdd_update().await;
        self.notice(&format!("Perfil HDD cambiado a {}", prof.label()))
            .await;
    }

    async fn handle_steps_slash(&mut self, rest: &str) {
        match rest.trim() {
            "strict" => {
                let next_strict = self.progress.enforcement() != ProgressEnforcementMode::Strict;
                self.progress_strict_override = Some(next_strict);
                self.progress.set_enforcement(if next_strict {
                    ProgressEnforcementMode::Strict
                } else {
                    ProgressEnforcementMode::Advisory
                });
                self.notice(&format!("Progreso Strict = {}", next_strict))
                    .await;
            }
            "clear" => {
                self.progress.clear();
                self.emit_progress_update(None).await;
                self.notice("Checklist de progreso limpiado.").await;
            }
            _ => {
                let sum = self.progress.summary();
                let active = sum.active_title.as_deref().unwrap_or("-");
                self.notice(&format!(
                    "Progreso: {}/{} ({}%) | activo={active} | modo={:?}",
                    sum.done,
                    sum.total,
                    sum.progress_pct,
                    self.progress.enforcement()
                ))
                .await;
            }
        }
    }

    async fn dispatch_to_autonomous(&mut self, custom_prompt: Option<String>) {
        let chk = self.progress.snapshot();
        let sum = chk.summary();
        let progress = ProgressView {
            revision: sum.revision,
            total: sum.total,
            done: sum.done,
            progress_pct: sum.progress_pct,
            active_title: sum.active_title,
            steps: chk
                .steps
                .into_iter()
                .map(|s| StepView {
                    id: s.id,
                    title: s.title,
                    status: match s.status {
                        StepStatus::Pending => "pending",
                        StepStatus::InProgress => "in_progress",
                        StepStatus::Done => "done",
                        StepStatus::Blocked => "blocked",
                        StepStatus::Skipped => "skipped",
                    }
                    .to_string(),
                    note: s.note,
                })
                .collect(),
        };
        let prompt = custom_prompt.unwrap_or_else(|| {
            format!(
                "Ejecutar plan HDD spec={}",
                self.hdd.spec_hash.as_deref().unwrap_or("fast")
            )
        });
        match self
            .autonomous
            .dispatch_plan(
                &prompt,
                self.hdd.spec_hash.as_deref(),
                vec!["src/lib.rs".into()],
                &prompt,
                &progress,
                &self.core_tx,
            )
            .await
        {
            Ok(order_id) => {
                self.notice(&format!(
                    "Plan promovido al Panel Autonomo (/dispatch -> {order_id})."
                ))
                .await;
            }
            Err(e) => {
                self.notice(&format!("error /dispatch: {e}")).await;
            }
        }
    }

    async fn emit_progress_update(&self, flow_id: Option<String>) {
        let chk = self.progress.snapshot();
        let sum = chk.summary();
        let steps = chk
            .steps
            .into_iter()
            .map(|s| StepView {
                id: s.id,
                title: s.title,
                status: match s.status {
                    StepStatus::Pending => "pending",
                    StepStatus::InProgress => "in_progress",
                    StepStatus::Done => "done",
                    StepStatus::Blocked => "blocked",
                    StepStatus::Skipped => "skipped",
                }
                .to_string(),
                note: s.note,
            })
            .collect();
        let _ = self
            .core_tx
            .send(CoreEvent::StepsUpdated {
                flow_id,
                progress: ProgressView {
                    revision: sum.revision,
                    total: sum.total,
                    done: sum.done,
                    progress_pct: sum.progress_pct,
                    active_title: sum.active_title,
                    steps,
                },
            })
            .await;
    }

    async fn emit_queue_update(&self) {
        let queued: Vec<String> = self.queued.iter().cloned().collect();
        let _ = self.core_tx.send(CoreEvent::QueueUpdated { queued }).await;
    }

    async fn emit_hdd_update(&self) {
        let inbox_items = HddWorkflow::list_inbox(&self.hdd_paths);
        let spec_hash_short = self
            .hdd
            .spec_hash
            .as_deref()
            .map(|s| s.chars().take(8).collect());
        let _ = self
            .core_tx
            .send(CoreEvent::HddUpdated(HddViewState {
                profile: self.hdd.profile.label().into(),
                phase: self.hdd.phase.label().into(),
                spec_hash_short,
                inbox_items,
                escalation_hint: None,
                backtrack_count: self.hdd.backtrack_count,
            }))
            .await;
    }

    async fn emit_tdd_update(&self) {
        let badge = self.tdd_session.as_ref().map(|s| {
            match s.phase_kind() {
                PhaseKind::Red => "RED",
                PhaseKind::RedStub => "STUB",
                PhaseKind::Green => "GREEN",
                PhaseKind::Refactor => "REFACTOR",
                PhaseKind::AmendPending => "AMEND",
                PhaseKind::CircuitOpen => "CIRCUIT",
            }
            .to_string()
        });
        let _ = self
            .core_tx
            .send(CoreEvent::TddUpdated {
                badge,
                strict: self.tdd_config.strict_review_red,
                pending_amend: None,
            })
            .await;
    }

    async fn notice(&self, message: &str) {
        let _ = self
            .core_tx
            .send(CoreEvent::StatusNotice {
                message: message.to_string(),
            })
            .await;
    }
}
