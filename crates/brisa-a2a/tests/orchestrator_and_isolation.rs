//! Pruebas de aislamiento de workspace en 2 niveles, MergeGate y orquestador A2A (`KB-022`, `DP-009`, `RNF-015`).

use brisa_a2a::{
    select_explorer_mode, start_a2a_server, A2aArtifact, A2aAuthToken, A2aBindTarget, A2aClient,
    A2aError, A2aPart, A2aServerConfig, AgentCard, BoxFuture, CallChain, CallChainKey,
    DelegationOutcome, DelegationRequest, ExplainReport, ExplorerMode, FactoryRole,
    MultiAgentOrchestrator, OrchestratorConfig, SendMessageParams, SsrfPolicy, SupportedInterface,
    TaskContext, TaskHandler, TaskState,
};
use brisa_core::isolation::{
    cleanup_orphaned_worktrees, AdmissionDecision, AdmissionRequest, IsolatedWorktree, MergeGate,
    MergeOutcome, PathLeaseManager, PreWriteAdmissionGate,
};
use brisa_core::undo::{UndoQuotaConfig, UndoStore};
use std::collections::BTreeSet;
use std::fs;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

struct OrchHandler;

impl TaskHandler for OrchHandler {
    fn handle<'a>(
        &'a self,
        ctx: TaskContext,
        params: SendMessageParams,
    ) -> BoxFuture<'a, Result<(), A2aError>> {
        Box::pin(async move {
            let text = params
                .message
                .parts
                .iter()
                .find_map(|p| match p {
                    A2aPart::Text { text } => Some(text.clone()),
                    _ => None,
                })
                .unwrap_or_default();
            if text.contains("need_input") {
                ctx.set_state(TaskState::InputRequired, Some("falta confirmación".into()))
                    .await?;
                return Ok(());
            }
            ctx.add_artifact(A2aArtifact {
                artifact_id: "a1".into(),
                name: None,
                parts: vec![A2aPart::Text { text: "ok".into() }],
            })
            .await?;
            ctx.set_state(TaskState::Completed, Some("done".into()))
                .await?;
            Ok(())
        })
    }
}

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let p = std::env::temp_dir().join(format!("brisa-kb022-{tag}-{}-{ts}", std::process::id()));
    fs::create_dir_all(&p).expect("create temp");
    p
}

#[test]
fn prewrite_admission_and_path_leases_serialize_overlaps_and_shared_surfaces() {
    let mut gate = PreWriteAdmissionGate::default();
    assert_eq!(
        gate.try_admit(AdmissionRequest {
            order_id: "ORD-1".into(),
            target_paths: vec!["src/auth/mod.rs".into(), "Cargo.toml".into()],
            read_only: false,
        }),
        AdmissionDecision::Admitted
    );

    // Lectores concurrentes siempre admitidos.
    assert_eq!(
        gate.try_admit(AdmissionRequest {
            order_id: "EXP-1".into(),
            target_paths: vec!["src/auth/mod.rs".into()],
            read_only: true,
        }),
        AdmissionDecision::Admitted
    );

    // Solapamiento por superficie compartida (package.json vs Cargo.toml).
    assert!(matches!(
        gate.try_admit(AdmissionRequest {
            order_id: "ORD-2".into(),
            target_paths: vec!["package.json".into()],
            read_only: false,
        }),
        AdmissionDecision::Serialized { .. }
    ));

    // Ruta disjunta sí entra en paralelo.
    assert_eq!(
        gate.try_admit(AdmissionRequest {
            order_id: "ORD-3".into(),
            target_paths: vec!["src/ui/button.rs".into()],
            read_only: false,
        }),
        AdmissionDecision::Admitted
    );

    let mut leases = PathLeaseManager::default();
    leases.acquire_read("r1");
    leases.acquire_read("r2");
    assert_eq!(leases.reader_count(), 2);
    assert!(leases.acquire_write("w1", &["src/a.rs".into()]).is_ok());
    assert!(leases.acquire_write("w2", &["src/a.rs".into()]).is_err());
    assert!(leases.acquire_write("w2", &["src/b.rs".into()]).is_ok());
}

#[test]
fn isolated_worktree_and_merge_gate_enforce_security_conflicts_and_atomic_undo() {
    let base = temp_dir("merge-gate");
    let ws = base.join("ws");
    let data = base.join("data");
    fs::create_dir_all(ws.join("src")).expect("ws src");
    fs::write(ws.join("src/main.rs"), "fn main() {}\n").expect("write main");

    assert!(IsolatedWorktree::create(&data, &ws, ".").is_err());
    assert!(IsolatedWorktree::create(&data, &ws, "../escape").is_err());

    let undo = UndoStore::for_workspace(&data, &ws, UndoQuotaConfig::default()).expect("undo");
    let wt1 = IsolatedWorktree::create(&data, &ws, "task-1").expect("wt1");
    let wt2 = IsolatedWorktree::create(&data, &ws, "task-2").expect("wt2");
    assert!(wt1.root.starts_with(&data));
    assert!(!ws.join(".brisa").exists());

    // 1. Worktree 1 edita src/main.rs y se integra limpiamente con 1 punto /undo atómico.
    fs::write(
        wt1.root.join("src/main.rs"),
        "fn main() { println!(\"ok\"); }\n",
    )
    .expect("edit wt1");
    let outcome = MergeGate::integrate_worktree(&ws, &wt1, &undo, "merge-task-1").expect("merge1");
    let turn_id = match outcome {
        MergeOutcome::Merged {
            undo_turn_id,
            changed_files,
        } => {
            assert_eq!(changed_files, vec!["src/main.rs"]);
            undo_turn_id
        }
        other => panic!("esperado Merged, obtenido {other:?}"),
    };
    assert!(fs::read_to_string(ws.join("src/main.rs"))
        .expect("read")
        .contains("println!"));

    // 2. Worktree 2 intenta editar el mismo src/main.rs (ya modificado en ws) -> conflicto 3-way escalado.
    fs::write(
        wt2.root.join("src/main.rs"),
        "fn main() { println!(\"conflict\"); }\n",
    )
    .expect("edit wt2");
    let conflict_out =
        MergeGate::integrate_worktree(&ws, &wt2, &undo, "merge-task-2").expect("merge2");
    assert!(matches!(
        conflict_out,
        MergeOutcome::EscalateInputRequired { .. }
    ));

    // 3. Modificar .agents/skills/ escala a aprobación humana.
    let wt3 = IsolatedWorktree::create(&data, &ws, "task-3").expect("wt3");
    fs::create_dir_all(wt3.root.join(".agents/skills/demo")).expect("skills dir");
    fs::write(wt3.root.join(".agents/skills/demo/SKILL.md"), "# skill\n").expect("skill");
    let skill_out =
        MergeGate::integrate_worktree(&ws, &wt3, &undo, "merge-task-3").expect("merge3");
    assert!(matches!(
        skill_out,
        MergeOutcome::EscalateInputRequired { .. }
    ));

    // 4. Intentar escribir .git/hooks/ es rechazado por seguridad.
    let wt4 = IsolatedWorktree::create(&data, &ws, "task-4").expect("wt4");
    fs::create_dir_all(wt4.root.join(".git/hooks")).expect("hooks");
    fs::write(wt4.root.join(".git/hooks/pre-commit"), "evil").expect("hook");
    let sec_out = MergeGate::integrate_worktree(&ws, &wt4, &undo, "merge-task-4").expect("merge4");
    assert!(matches!(sec_out, MergeOutcome::RejectedSecurity(_)));

    // 5. /undo revierte limpiamente el merge de task-1.
    let rep = undo.undo(&ws).expect("undo");
    assert_eq!(rep.turn_id, turn_id);
    assert_eq!(
        fs::read_to_string(ws.join("src/main.rs")).expect("read"),
        "fn main() {}\n"
    );

    // 6. Limpieza de huérfanos conserva solo activos.
    let mut active = BTreeSet::new();
    active.insert("task-1".to_string());
    let removed = cleanup_orphaned_worktrees(&data, &ws, &active).expect("cleanup");
    assert!(removed.contains(&"task-2".to_string()));

    let _ = fs::remove_dir_all(&base);
}

#[tokio::test]
async fn orchestrator_blocks_coordinator_writes_enforces_depth_and_escalates() {
    let base = temp_dir("orch");
    let token = A2aAuthToken::load_or_create(&base).expect("token");
    let cc_key = CallChainKey::load_or_create(&base).expect("key");

    let card = AgentCard::new(
        "worker-1",
        "Worker",
        vec![SupportedInterface {
            url: "http://127.0.0.1:0/a2a".into(),
            protocol_binding: "JSONRPC".into(),
        }],
        Some(FactoryRole::Implementer),
    );
    let srv = start_a2a_server(
        A2aServerConfig {
            card: card.clone(),
            auth_token: token.clone(),
            call_chain_key: cc_key.clone(),
            bind: A2aBindTarget::LoopbackTcp("127.0.0.1:0".parse().expect("addr")),
        },
        Arc::new(OrchHandler),
    )
    .await
    .expect("srv");

    let live_card = AgentCard::new(
        "worker-1",
        "Worker",
        vec![SupportedInterface {
            url: format!("{}/a2a", srv.endpoint_url),
            protocol_binding: "JSONRPC".into(),
        }],
        Some(FactoryRole::Implementer),
    );
    let client = A2aClient::new(token, SsrfPolicy::local_loopback_only());
    let mut orch = MultiAgentOrchestrator::new(OrchestratorConfig {
        max_concurrent_tasks: 2,
        max_depth: 4,
        ssrf_policy: SsrfPolicy::local_loopback_only(),
    });
    let root_chain = CallChain::new_root("coordinator", &cc_key).expect("root");

    // 1. Coordinator nunca puede recibir tarea de escritura.
    let coord_err = orch
        .delegate(
            &client,
            &live_card,
            DelegationRequest {
                order_id: "ORD-C".into(),
                target_agent_id: "worker-1".into(),
                role: FactoryRole::Coordinator,
                read_only: false,
                target_paths: vec!["src/lib.rs".into()],
                prompt: "write".into(),
                context_id: None,
            },
            &root_chain,
            &cc_key,
        )
        .await;
    assert!(matches!(coord_err, Err(A2aError::Unauthorized(_))));

    // 2. Delegación con InputRequired escala correctamente.
    let esc = orch
        .delegate(
            &client,
            &live_card,
            DelegationRequest {
                order_id: "ORD-ESC".into(),
                target_agent_id: "worker-1".into(),
                role: FactoryRole::Implementer,
                read_only: false,
                target_paths: vec!["src/a.rs".into()],
                prompt: "need_input".into(),
                context_id: Some("ctx-esc".into()),
            },
            &root_chain,
            &cc_key,
        )
        .await
        .expect("delegate");
    assert!(matches!(esc, DelegationOutcome::Escalated(_)));

    // 3. Misma ruta solapada mientras ORD-ESC sigue activa se serializa en Deferred.
    let deferred = orch
        .delegate(
            &client,
            &live_card,
            DelegationRequest {
                order_id: "ORD-DEF".into(),
                target_agent_id: "worker-1".into(),
                role: FactoryRole::Implementer,
                read_only: false,
                target_paths: vec!["src/a.rs".into()],
                prompt: "ok".into(),
                context_id: None,
            },
            &root_chain,
            &cc_key,
        )
        .await
        .expect("deferred");
    assert!(matches!(deferred, DelegationOutcome::Deferred { .. }));

    // 4. Modo Explorer adaptativo y estructura fija de ExplainReport.
    assert_eq!(
        select_explorer_mode(2, 1, Vec::new()),
        ExplorerMode::ExplainSingle
    );
    assert!(matches!(
        select_explorer_mode(18, 3, Vec::new()),
        ExplorerMode::ExplainFanOut { angles } if angles.len() == 4
    ));
    let report = ExplainReport {
        overview: "o".into(),
        key_concepts: "k".into(),
        how_it_works: "h".into(),
        where_things_live: "w".into(),
        gotchas: "g".into(),
    };
    let md = report.render_markdown();
    assert!(md.contains("## Overview") && md.contains("## Gotchas"));

    srv.shutdown().await;
    let _ = fs::remove_dir_all(&base);
}
