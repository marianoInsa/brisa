//! Pruebas E2E de continuidad bidireccional Panel Autónomo <-> Copiloto y CLI Opción B (`KB-024`, `CA-008`, `CA-014`, `CA-016`).

use brisa::cli::{parse_args, Command, RunOptions};
use brisa::copilot_runtime::{CopilotConfig, CopilotController};
use brisa_a2a::TaskState;
use brisa_core::factory::EvidenceArtifact;
use brisa_core::security::{ApprovalMode, Redactor};
use brisa_llm::{
    CanonicalRequest, LlmError, LlmProvider, ProviderFamily, ProviderTurnMeta, StreamEvent,
};
use brisa_tui::{ActiveTab, CoreEvent, UiAction};
use std::fs;
use std::future::Future;
use std::pin::Pin;
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::mpsc;

struct DummyProvider;

impl LlmProvider for DummyProvider {
    fn provider_id(&self) -> &str {
        "dummy"
    }

    fn family(&self) -> ProviderFamily {
        ProviderFamily::Anthropic
    }

    fn build_request_body(&self, _req: &CanonicalRequest) -> Result<String, LlmError> {
        Ok("{}".into())
    }

    fn stream<'a>(
        &'a self,
        _req: &'a CanonicalRequest,
        _tx: mpsc::Sender<Result<StreamEvent, LlmError>>,
        _cancel: brisa_llm::CancellationSignal,
    ) -> Pin<Box<dyn Future<Output = Result<ProviderTurnMeta, LlmError>> + Send + 'a>> {
        Box::pin(async {
            Ok(ProviderTurnMeta {
                status: 200,
                prefix_hash: String::new(),
                quota: None,
                attempts: 1,
                cancelled: false,
            })
        })
    }
}

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let p = std::env::temp_dir().join(format!("brisa-kb024-{tag}-{}-{ts}", std::process::id()));
    fs::create_dir_all(&p).expect("create temp");
    p
}

#[test]
fn cli_supports_autonomous_flag_and_a2a_serve_loopback_only() {
    assert_eq!(
        parse_args(["brisa".into(), "--autonomous".into()]),
        Ok(Command::Run(RunOptions {
            start_autonomous: true,
            ..Default::default()
        }))
    );

    assert_eq!(
        parse_args(["brisa".into(), "a2a".into(), "serve".into()]),
        Ok(Command::A2aServe {
            listen: None,
            socket: None,
        })
    );

    assert_eq!(
        parse_args([
            "brisa".into(),
            "a2a".into(),
            "serve".into(),
            "--listen".into(),
            "127.0.0.1:8787".into(),
        ]),
        Ok(Command::A2aServe {
            listen: Some("127.0.0.1:8787".parse().expect("addr")),
            socket: None,
        })
    );

    // RNF-015: nunca permitir exposición en 0.0.0.0 en v1.0.
    assert!(parse_args([
        "brisa".into(),
        "a2a".into(),
        "serve".into(),
        "--listen".into(),
        "0.0.0.0:8787".into(),
    ])
    .is_err());
}

#[tokio::test]
async fn bidirectional_dispatch_drilldown_resume_preflight_and_return_work() {
    let base = temp_dir("continuity");
    let ws = base.join("ws");
    let data = base.join("data");
    fs::create_dir_all(ws.join("src")).expect("ws src");
    fs::write(ws.join("src/lib.rs"), "pub fn ok() -> bool { true }\n").expect("write lib");

    let redactor = Redactor::ephemeral().expect("redactor");
    let (core_tx, mut core_rx) = mpsc::channel::<CoreEvent>(64);
    let (action_tx, action_rx) = mpsc::channel::<UiAction>(32);

    let mut ctrl = CopilotController::new(
        CopilotConfig {
            workspace_root: ws.clone(),
            brisa_data_dir: data.clone(),
            approval_mode: ApprovalMode::Auto,
            family: ProviderFamily::Anthropic,
            model: "claude-sonnet-4".into(),
            max_turns: 4,
            tdd_enabled: false,
            tdd_review_red: false,
        },
        Box::new(DummyProvider),
        redactor,
        core_tx.clone(),
    )
    .expect("ctrl");

    // Arranque perezoso: el servidor A2A NO arranca hasta que haya /dispatch.
    assert!(!ctrl.autonomous.is_server_running());

    // 1. /dispatch con needs_human: dispara servidor A2A perezoso, mise/orders y alerta InputRequired.
    assert!(ctrl
        .handle_slash_command("/dispatch needs_human: confirmar migracion")
        .await
        .expect("dispatch"));
    assert!(ctrl.autonomous.is_server_running());
    assert_eq!(ctrl.autonomous.flows.len(), 1);
    let flow_id = ctrl
        .autonomous
        .flows
        .keys()
        .next()
        .cloned()
        .expect("flow_id");
    assert_eq!(
        ctrl.autonomous.flows[&flow_id].task_state,
        TaskState::InputRequired
    );
    assert!(ctrl.autonomous.factory_dir.join("mise.json").exists());
    assert!(ctrl
        .autonomous
        .factory_dir
        .join("orders-next.json")
        .exists());
    assert!(ctrl.autonomous.factory_dir.join("orders.json").exists());

    // 2. Pre-Flight bloquea auto-land mientras no exista evidencia verificada.
    ctrl.autonomous.toggle_auto_land(&core_tx).await;
    let mut saw_preflight_block = false;
    let mut saw_alert = false;
    while let Ok(ev) = core_rx.try_recv() {
        match ev {
            CoreEvent::AlertRaised(a) if a.flow_id == flow_id => saw_alert = true,
            CoreEvent::AutoLandStatusChanged { enabled, reason } if !enabled => {
                if reason.unwrap_or_default().contains("Pre-Flight") {
                    saw_preflight_block = true;
                }
            }
            _ => {}
        }
    }
    assert!(saw_alert);
    assert!(saw_preflight_block);

    // 3. Ejecutar loop del controlador para probar DrillDownFlow -> respuesta humana -> /return.
    let handle = tokio::spawn(async move {
        ctrl.run_event_loop(action_rx).await.expect("loop");
        ctrl
    });

    // Drill-down desde Panel hacia Copiloto.
    action_tx
        .send(UiAction::DrillDownFlow(flow_id.clone()))
        .await
        .expect("drilldown");
    // Enviar respuesta humana para resolver InputRequired sobre el mismo taskId A2A.
    action_tx
        .send(UiAction::SubmitOrQueue("aprobado continuar".into()))
        .await
        .expect("reply");
    // Volver al Panel Autónomo sin pérdida de contexto.
    action_tx
        .send(UiAction::SubmitOrQueue("/return".into()))
        .await
        .expect("return");

    tokio::time::sleep(std::time::Duration::from_millis(80)).await;
    action_tx.send(UiAction::Quit).await.expect("quit");

    let mut ctrl = handle.await.expect("join ctrl");
    assert_eq!(
        ctrl.autonomous.flows[&flow_id].task_state,
        TaskState::Completed
    );
    assert!(ctrl.attached_flow.is_none());

    let mut saw_tab_copilot = false;
    let mut saw_alert_cleared = false;
    let mut saw_tab_autonomous = false;
    while let Ok(ev) = core_rx.try_recv() {
        match ev {
            CoreEvent::TabChanged(ActiveTab::Copilot) => saw_tab_copilot = true,
            CoreEvent::AlertCleared { flow_id: fid } if fid == flow_id => saw_alert_cleared = true,
            CoreEvent::TabChanged(ActiveTab::Autonomous) => saw_tab_autonomous = true,
            _ => {}
        }
    }
    assert!(saw_tab_copilot);
    assert!(saw_alert_cleared);
    assert!(saw_tab_autonomous);

    // 4. Sin verificación no hay merge; tras attach_verified_evidence sí integra.
    assert!(ctrl
        .autonomous
        .decide_flow(&flow_id, true, &core_tx)
        .await
        .is_err());
    let head = ctrl.autonomous.flows[&flow_id]
        .order
        .current_head_sha
        .clone();
    ctrl.autonomous
        .attach_verified_evidence(
            &flow_id,
            vec!["src/lib.rs".into()],
            EvidenceArtifact {
                order_id: flow_id.clone(),
                head_sha: head,
                files_changed: 1,
                lines_added: 5,
                lines_removed: 1,
                risk_zone: "low".into(),
                e2e_passed: true,
                invariants_passed: true,
                holdout_passed: Some(true),
                mutation_survived: Some(0),
                cross_model_verdict: "approved".into(),
                trace_paths: Vec::new(),
                created_at_unix: 1_700_000_000,
            },
            &core_tx,
        )
        .await
        .expect("attach");
    ctrl.autonomous
        .decide_flow(&flow_id, true, &core_tx)
        .await
        .expect("merge");

    ctrl.autonomous.shutdown().await;
    let _ = fs::remove_dir_all(&base);
}
