use brisa::copilot_runtime::{CopilotConfig, CopilotController};
use brisa_core::design::artifacts::ReflectiveHeader;
use brisa_core::design::{
    AdversarialCritiqueReport, CandidateApproach, CritiqueVerdict, DecisionMatrixArtifact,
    DescribeArtifact, DesignPlanArtifact, DiagnoseArtifact, HddPhase, JudgmentTag, MatrixCell,
    ProblemStatementArtifact, UseCaseItem, UseCasesArtifact, WorkType,
};
use brisa_core::security::{ApprovalMode, Redactor};
use brisa_core::tdd::PhaseKind;
use brisa_core::tools::ToolInvocation;
use brisa_llm::{
    BoxFuture, CanonicalRequest, LlmError, LlmProvider, ProviderFamily, ProviderTurnMeta,
    StopReason, StreamEvent,
};
use brisa_tui::{CoreEvent, UiAction};
use serde_json::json;
use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let p = std::env::temp_dir().join(format!(
            "brisa-e2e-{prefix}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        brisa_core::platform::ensure_private_dir(&p).unwrap();
        Self(p)
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct MockProvider {
    turns: Arc<Mutex<VecDeque<Vec<StreamEvent>>>>,
    seen_tools_hashes: Arc<Mutex<Vec<String>>>,
}

impl LlmProvider for MockProvider {
    fn provider_id(&self) -> &str {
        "mock"
    }

    fn family(&self) -> ProviderFamily {
        ProviderFamily::Anthropic
    }

    fn build_request_body(&self, req: &CanonicalRequest) -> Result<String, LlmError> {
        Ok(serde_json::to_string(&req.tools).unwrap_or_default())
    }

    fn stream<'a>(
        &'a self,
        req: &'a CanonicalRequest,
        tx: mpsc::Sender<Result<StreamEvent, LlmError>>,
        cancel: brisa_llm::CancellationSignal,
    ) -> BoxFuture<'a, Result<ProviderTurnMeta, LlmError>> {
        Box::pin(async move {
            let tools_json = serde_json::to_string(&req.tools).unwrap();
            self.seen_tools_hashes
                .lock()
                .unwrap()
                .push(tools_json.clone());

            let events = self.turns.lock().unwrap().pop_front().unwrap_or_else(|| {
                vec![
                    StreamEvent::TextDelta("ok".into()),
                    StreamEvent::Done(StopReason::EndTurn),
                ]
            });

            for ev in events {
                if cancel.is_cancelled() {
                    break;
                }
                let _ = tx.send(Ok(ev)).await;
                tokio::task::yield_now().await;
            }

            Ok(ProviderTurnMeta {
                status: 200,
                prefix_hash: tools_json,
                quota: None,
                attempts: 1,
                cancelled: cancel.is_cancelled(),
            })
        })
    }
}

#[tokio::test]
async fn tdd_preserves_fixed_tool_schema_and_couples_with_hdd_dev_and_backtrack() {
    let ws = TempDirGuard::new("ws");
    let data = TempDirGuard::new("data");
    fs::create_dir_all(ws.0.join("src")).unwrap();
    fs::write(
        ws.0.join("src/lib.rs"),
        "pub fn add(a: i32, b: i32) -> i32 { a + b }\n",
    )
    .unwrap();

    let turns = Arc::new(Mutex::new(VecDeque::from([
        vec![
            StreamEvent::TextDelta("listo".into()),
            StreamEvent::Done(StopReason::EndTurn),
        ],
        vec![
            StreamEvent::TextDelta("post-tdd".into()),
            StreamEvent::Done(StopReason::EndTurn),
        ],
    ])));
    let hashes = Arc::new(Mutex::new(Vec::new()));
    let provider = Box::new(MockProvider {
        turns,
        seen_tools_hashes: Arc::clone(&hashes),
    });

    let (core_tx, mut core_rx) = mpsc::channel::<CoreEvent>(64);
    let (_ui_tx, mut ui_rx) = mpsc::channel::<UiAction>(16);

    let mut ctrl = CopilotController::new(
        CopilotConfig {
            workspace_root: ws.0.clone(),
            brisa_data_dir: data.0.clone(),
            approval_mode: ApprovalMode::Auto,
            family: ProviderFamily::Anthropic,
            model: "claude-sonnet-4-5".into(),
            max_turns: 4,
            tdd_enabled: false,
            tdd_review_red: false,
        },
        provider,
        Redactor::from_key([3u8; 32]),
        core_tx,
    )
    .unwrap();

    let baseline_tools_json = serde_json::to_string(&ctrl.req.tools).unwrap();

    // Turno 1 sin TDD.
    ctrl.run_next_prompt("hola".into(), &mut ui_rx)
        .await
        .unwrap();

    // Activar TDD en caliente (/tdd on) -> schema de tools NO cambia (OPT-005).
    assert!(ctrl.handle_slash_command("/tdd on").await.unwrap());
    assert_eq!(
        serde_json::to_string(&ctrl.req.tools).unwrap(),
        baseline_tools_json
    );
    assert_eq!(
        ctrl.tdd_session.as_ref().unwrap().phase_kind(),
        PhaseKind::Red
    );

    // En RED bloquea escribir código productivo en src/lib.rs.
    let blocked = ctrl
        .executor
        .execute_one(&ToolInvocation {
            id: "w1".into(),
            name: "write_file".into(),
            input: json!({ "path": "src/lib.rs", "content": "pub fn add() -> i32 { 0 }" }),
        })
        .await;
    assert!(blocked.is_error);

    // Turno 2 con TDD activo -> la nota lleva nonce y el schema de tools enviado al LLM es idéntico.
    ctrl.run_next_prompt("continua".into(), &mut ui_rx)
        .await
        .unwrap();
    {
        let seen = hashes.lock().unwrap();
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0], seen[1]);
        assert_eq!(seen[0], baseline_tools_json);
    }

    // Verificar que la nota inyectada contiene el tag de nonce (OPT-015).
    let expected_tag = format!("<brisa_ctx_{}>", ctrl.nonce.as_str());
    let has_nonce_note = ctrl.req.stable_messages.iter().any(|m| {
        m.blocks.iter().any(|b| match b {
            brisa_llm::ContentBlock::Text { text } => text.contains(&expected_tag),
            _ => false,
        })
    });
    assert!(has_nonce_note);

    // Desactivar TDD y probar acople automático HDD Estándar -> DEV -> BACKTRACK.
    assert!(ctrl.handle_slash_command("/tdd off").await.unwrap());
    ctrl.tdd_explicitly_disabled = false;
    assert!(ctrl.handle_slash_command("/hdd std").await.unwrap());

    let h = ReflectiveHeader {
        what_we_know: vec!["a".into()],
        what_we_need_to_know: vec!["b?".into()],
        where_we_are_at: "phase".into(),
        where_we_are_going: "next".into(),
    };
    ctrl.hdd
        .advance_to_diagnose(&DescribeArtifact {
            header: h.clone(),
            paragraph: "Dev dice que falta endpoint.".into(),
        })
        .unwrap();
    ctrl.hdd
        .advance_to_delimit(&DiagnoseArtifact {
            header: h.clone(),
            work_type: WorkType::CapabilityGap,
            known_facts: vec!["ruta libre".into()],
            context_and_scale: "10 req/s".into(),
            explicit_constraints: vec!["< 5 MB".into()],
            unstated_requirements: vec![],
            known_unknowns: vec!["formato JSON?".into()],
            hypotheses_and_experiments: vec![],
            codebase_evidence_refs: vec!["src/lib.rs".into()],
            prior_art_critique: "none".into(),
        })
        .unwrap();
    let mut prob = ProblemStatementArtifact {
        header: h.clone(),
        symptom_to_problem_title: "Titulo".into(),
        problem_statement_succinct: "Problema".into(),
        explicitly_out_of_scope: vec!["Auth".into()],
        approved_by_human: true,
        approved_at: Some(1),
        spec_hash: String::new(),
    };
    let mut ucs = UseCasesArtifact {
        header: h.clone(),
        items: vec![UseCaseItem {
            id: "UC-1".into(),
            what_user_accomplishes: "Sumar".into(),
            how_mechanism: "PENDING_DESIGN".into(),
        }],
    };
    let spec_hash = ctrl
        .hdd
        .approve_and_advance_to_direction(&mut prob, &ucs)
        .unwrap();
    let matrix = DecisionMatrixArtifact {
        decision_question: "Como?".into(),
        salient_criteria: vec!["Simplicidad".into()],
        candidate_approaches: vec![
            CandidateApproach {
                id: "a".into(),
                title: "A".into(),
                summary: "A".into(),
            },
            CandidateApproach {
                id: "status_quo".into(),
                title: "SQ".into(),
                summary: "SQ".into(),
            },
        ],
        matrix_cells: vec![
            MatrixCell {
                criterion: "Simplicidad".into(),
                approach_id: "a".into(),
                objective_aspect_text: "Cambia API?".into(),
                judgment_tag: JudgmentTag::Challenge,
                inline_questions: vec!["?".into()],
            },
            MatrixCell {
                criterion: "Simplicidad".into(),
                approach_id: "status_quo".into(),
                objective_aspect_text: "No hace nada".into(),
                judgment_tag: JudgmentTag::Blocking,
                inline_questions: vec![],
            },
        ],
        document_of_despair: "No duplicar".into(),
    };
    let critique = AdversarialCritiqueReport {
        spec_hash: spec_hash.clone(),
        complecting_findings: vec![],
        all_green_column_detected: false,
        missing_unknowns_detected: false,
        spec_drift_detected: false,
        overengineering_findings: vec![],
        verdict: CritiqueVerdict::Pass,
        clean_window_verified: true,
    };
    ctrl.hdd
        .advance_to_design(&matrix, true, &critique)
        .unwrap();

    ucs.items[0].how_mechanism = "fn add".into();
    let plan = DesignPlanArtifact {
        header: h,
        selected_approach_id: "a".into(),
        problem_statement_hash: spec_hash,
        module_boundaries: vec!["lib".into()],
        public_contracts_and_invariants: vec!["puro".into()],
        files_to_modify: vec!["src/lib.rs".into()],
        use_case_how_mappings: vec![("UC-1".into(), "fn add".into())],
        external_verification_commands: vec!["cargo test".into()],
        backtrack_triggers: vec!["overflow".into()],
    };

    // Entrar a DEV en Estándar activa TDD automáticamente (DP-022).
    ctrl.enter_hdd_dev_phase(&plan, &ucs).await.unwrap();
    assert_eq!(ctrl.hdd.phase, HddPhase::Dev);
    assert!(ctrl.tdd_session.is_some());

    // BACKTRACK limpia estado TDD y desbloquea.
    ctrl.trigger_hdd_backtrack("cambio de requisitos", false)
        .await
        .unwrap();
    assert!(ctrl.tdd_session.is_none());
    assert!(ctrl.hdd.spec_hash.is_none());

    // Drenar eventos emitidos sin errores.
    while core_rx.try_recv().is_ok() {}
}

#[test]
fn synthesizes_valid_tool_results_for_interrupted_ids() {
    let msg = brisa_llm::synthesize_steering_tool_results(&[
        ("t1".into(), brisa_llm::SteeringDisposition::Skipped),
        (
            "t2".into(),
            brisa_llm::SteeringDisposition::MovedToBackground {
                job_id: "job_9".into(),
            },
        ),
    ]);
    assert_eq!(msg.role, brisa_llm::Role::Tool);
    assert_eq!(msg.blocks.len(), 2);
    assert!(matches!(
        &msg.blocks[0],
        brisa_llm::ContentBlock::ToolResult { tool_use_id, content, is_error: false }
        if tool_use_id == "t1" && content == "[skipped: user steering]"
    ));
    assert!(matches!(
        &msg.blocks[1],
        brisa_llm::ContentBlock::ToolResult { tool_use_id, content, is_error: false }
        if tool_use_id == "t2" && content == "[moved to bg: job_id=job_9]"
    ));
}

#[tokio::test]
async fn strict_progress_blocks_mutation_nudges_end_turn_and_preserves_tool_schema() {
    let ws = TempDirGuard::new("prog-e2e");
    let data = TempDirGuard::new("prog-data");
    fs::create_dir_all(ws.0.join("src")).unwrap();
    fs::write(ws.0.join("src/main.rs"), "fn main() {}\n").unwrap();

    // Turno 1: intenta escribir sin update_steps (bloqueado en Strict),
    // luego declara update_steps (in_progress) y trata de cerrar EndTurn -> recibe 1 nudge y cierra.
    let turns = Arc::new(Mutex::new(VecDeque::from([
        vec![
            StreamEvent::ToolUseStart {
                id: "u1".into(),
                name: "update_steps".into(),
            },
            StreamEvent::ToolUseInputDelta {
                id: "u1".into(),
                partial_json: r#"{"steps":[{"title":"Editar main","status":"in_progress"}]}"#
                    .into(),
            },
            StreamEvent::Done(StopReason::ToolUse),
        ],
        vec![
            StreamEvent::TextDelta("casi listo".into()),
            StreamEvent::Done(StopReason::EndTurn),
        ],
        vec![
            StreamEvent::ToolUseStart {
                id: "u2".into(),
                name: "update_steps".into(),
            },
            StreamEvent::ToolUseInputDelta {
                id: "u2".into(),
                partial_json: r#"{"steps":[{"title":"Editar main","status":"done"}]}"#.into(),
            },
            StreamEvent::Done(StopReason::ToolUse),
        ],
        vec![
            StreamEvent::TextDelta("cerrado".into()),
            StreamEvent::Done(StopReason::EndTurn),
        ],
    ])));
    let hashes = Arc::new(Mutex::new(Vec::new()));
    let provider = Box::new(MockProvider {
        turns,
        seen_tools_hashes: Arc::clone(&hashes),
    });

    let (core_tx, mut core_rx) = mpsc::channel::<CoreEvent>(64);
    let (_ui_tx, mut ui_rx) = mpsc::channel::<UiAction>(16);

    let mut ctrl = CopilotController::new(
        CopilotConfig {
            workspace_root: ws.0.clone(),
            brisa_data_dir: data.0.clone(),
            approval_mode: ApprovalMode::Auto,
            family: ProviderFamily::Anthropic,
            model: "claude-sonnet-4-5".into(),
            max_turns: 8,
            tdd_enabled: false,
            tdd_review_red: false,
        },
        provider,
        Redactor::from_key([8u8; 32]),
        core_tx,
    )
    .unwrap();

    assert_eq!(ctrl.req.tools.len(), 7);
    let baseline = serde_json::to_string(&ctrl.req.tools).unwrap();

    // /steps strict activa ProgressEnforcementMode::Strict en Copiloto Rápido.
    assert!(ctrl.handle_slash_command("/steps strict").await.unwrap());
    let blocked = ctrl
        .executor
        .execute_one(&ToolInvocation {
            id: "w_pre".into(),
            name: "write_file".into(),
            input: json!({ "path": "src/main.rs", "content": "fn main() {}" }),
        })
        .await;
    assert!(blocked.is_error);
    assert!(
        blocked.content.contains("transparencia de progreso"),
        "actual: {}",
        blocked.content
    );

    ctrl.run_next_prompt("haz el cambio".into(), &mut ui_rx)
        .await
        .unwrap();

    // Todos los turnos mantuvieron exactamente el mismo schema de 7 tools (OPT-005).
    {
        let seen = hashes.lock().unwrap();
        assert_eq!(seen.len(), 4);
        assert!(seen.iter().all(|h| h == &baseline));
    }

    // Se emitió CoreEvent::StepsUpdated con 100% al cerrar.
    let mut saw_100 = false;
    while let Ok(ev) = core_rx.try_recv() {
        if let CoreEvent::StepsUpdated { progress, .. } = ev {
            if progress.progress_pct == 100 {
                saw_100 = true;
            }
        }
    }
    assert!(saw_100);
}
