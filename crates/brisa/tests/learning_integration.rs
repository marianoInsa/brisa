use brisa::copilot_runtime::{CopilotConfig, CopilotController};
use brisa_core::platform::canonical_repo_hash;
use brisa_core::security::{ApprovalMode, Redactor};
use brisa_core::session::{append_record, now_unix_ms, SessionEvent};
use brisa_learn::{FrictionSignal, SignalKind, SignatureKey};
use brisa_llm::{
    BoxFuture, CanonicalRequest, ContentBlock, LlmError, LlmProvider, ProviderFamily,
    ProviderTurnMeta, ReasoningEffort, StopReason, StreamEvent,
};
use brisa_tui::{AppState, CoreEvent, SkillScopeView, UiAction};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::mpsc;

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "brisa-learning-{prefix}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        brisa_core::platform::ensure_private_dir(&path).expect("temp dir");
        Self(path)
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct OkProvider;

impl LlmProvider for OkProvider {
    fn provider_id(&self) -> &str {
        "mock"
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
        tx: mpsc::Sender<Result<StreamEvent, LlmError>>,
        cancel: brisa_llm::CancellationSignal,
    ) -> BoxFuture<'a, Result<ProviderTurnMeta, LlmError>> {
        Box::pin(async move {
            if !cancel.is_cancelled() {
                let _ = tx.send(Ok(StreamEvent::TextDelta("ok".into()))).await;
                let _ = tx.send(Ok(StreamEvent::Done(StopReason::EndTurn))).await;
            }
            Ok(ProviderTurnMeta {
                status: 200,
                prefix_hash: "mock".into(),
                quota: None,
                attempts: 1,
                cancelled: cancel.is_cancelled(),
            })
        })
    }
}

struct CapturingProvider {
    requests: Arc<Mutex<Vec<CanonicalRequest>>>,
    events: Vec<Result<StreamEvent, LlmError>>,
}

impl LlmProvider for CapturingProvider {
    fn provider_id(&self) -> &str {
        "capture"
    }

    fn family(&self) -> ProviderFamily {
        ProviderFamily::Anthropic
    }

    fn build_request_body(&self, req: &CanonicalRequest) -> Result<String, LlmError> {
        Ok(serde_json::to_string(req).unwrap_or_default())
    }

    fn stream<'a>(
        &'a self,
        req: &'a CanonicalRequest,
        tx: mpsc::Sender<Result<StreamEvent, LlmError>>,
        cancel: brisa_llm::CancellationSignal,
    ) -> BoxFuture<'a, Result<ProviderTurnMeta, LlmError>> {
        self.requests.lock().unwrap().push(req.clone());
        let events = self.events.clone();
        Box::pin(async move {
            for event in events {
                if cancel.is_cancelled() {
                    break;
                }
                let _ = tx.send(event).await;
                tokio::task::yield_now().await;
            }
            Ok(ProviderTurnMeta {
                status: 200,
                prefix_hash: "capture".into(),
                quota: None,
                attempts: 1,
                cancelled: cancel.is_cancelled(),
            })
        })
    }
}

fn capture_provider(
    events: Vec<Result<StreamEvent, LlmError>>,
) -> (Box<dyn LlmProvider>, Arc<Mutex<Vec<CanonicalRequest>>>) {
    let requests = Arc::new(Mutex::new(Vec::new()));
    (
        Box::new(CapturingProvider {
            requests: Arc::clone(&requests),
            events,
        }),
        requests,
    )
}

fn make_controller_with(
    ws: &TempDirGuard,
    data: &TempDirGuard,
    core_tx: mpsc::Sender<CoreEvent>,
    redactor: Redactor,
    provider: Box<dyn LlmProvider>,
) -> CopilotController {
    CopilotController::new(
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
        redactor,
        core_tx,
    )
    .expect("controller")
}

fn make_controller(
    ws: &TempDirGuard,
    data: &TempDirGuard,
    core_tx: mpsc::Sender<CoreEvent>,
) -> CopilotController {
    make_controller_with(
        ws,
        data,
        core_tx,
        Redactor::from_key([11u8; 32]),
        Box::new(OkProvider),
    )
}

fn seed_draft(ctrl: &mut CopilotController, text: &str) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEED_COUNTER: AtomicU64 = AtomicU64::new(1);
    let seed = SEED_COUNTER.fetch_add(1, Ordering::Relaxed);
    let now = now_unix_ms();
    let signature = SignatureKey::from_text(text);
    let make = |session_id: &str| FrictionSignal {
        kind: SignalKind::ExplicitCorrectionHighSignal,
        session_id: session_id.into(),
        seq: 1,
        ts_unix_ms: now,
        excerpt: text.into(),
        signature: signature.clone(),
        high_signal: true,
    };
    let created = ctrl
        .learn_monitor
        .observe(
            &[
                make(&format!("seed-a-{seed}")),
                make(&format!("seed-b-{seed}")),
            ],
            now,
        )
        .expect("observe");
    assert_eq!(created.len(), 1, "seed should create one proposal");
    created[0].id.clone()
}

fn drain(rx: &mut mpsc::Receiver<CoreEvent>) -> Vec<CoreEvent> {
    let mut events = Vec::new();
    while let Ok(ev) = rx.try_recv() {
        events.push(ev);
    }
    events
}

fn notice_texts(events: &[CoreEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|ev| match ev {
            CoreEvent::StatusNotice { message } => Some(message.clone()),
            _ => None,
        })
        .collect()
}

fn any_notice_contains(events: &[CoreEvent], needle: &str) -> bool {
    notice_texts(events)
        .iter()
        .any(|message| message.contains(needle))
}

fn extract_token(text: &str) -> String {
    text.lines()
        .filter_map(|line| line.split("token=").nth(1))
        .filter_map(|rest| rest.split_whitespace().next())
        .map(|token| {
            token
                .trim_matches(|c: char| !c.is_ascii_hexdigit())
                .to_string()
        })
        .find(|token| !token.is_empty())
        .unwrap_or_default()
}

fn last_skill_entry(events: &[CoreEvent], id: &str) -> Option<brisa_tui::SkillEntryView> {
    events.iter().rev().find_map(|ev| match ev {
        CoreEvent::SkillsListUpdated { skills } => {
            skills.iter().find(|entry| entry.id == id).cloned()
        }
        _ => None,
    })
}

fn has_active_event(events: &[CoreEvent], id: &str) -> bool {
    events.iter().any(|ev| match ev {
        CoreEvent::ActiveSkillsUpdated { skills } => skills.iter().any(|s| s == id),
        _ => false,
    })
}

fn managed_skill_content(name: &str, rule: &str) -> String {
    format!(
        "---\nname: {name}\ndescription: \"Habilidad de prueba\"\nmetadata:\n  brisa:\n    schema: 1\n    approved_at: 1700000000000\n    priority: high\n    triggers:\n      - {name}\n    evidence:\n      - \"session=s1 seq=1 ts=1700000000000\"\n---\n# {name}\n\n## Regla\n{rule}\n"
    )
}

fn external_skill_content(name: &str, rule: &str) -> String {
    format!("---\nname: {name}\ndescription: Habilidad externa manual\n---\n## Regla\n{rule}\n")
}

#[tokio::test]
async fn approve_draft_activates_injects_and_emits_mapped_tui_events() {
    let ws = TempDirGuard::new("ws-approve");
    let data = TempDirGuard::new("data-approve");
    let (core_tx, mut core_rx) = mpsc::channel::<CoreEvent>(256);
    let mut ctrl = make_controller(&ws, &data, core_tx);

    ctrl.emit_initial_state().await;
    let initial = drain(&mut core_rx);
    assert!(initial
        .iter()
        .any(|ev| matches!(ev, CoreEvent::ActiveSkillsUpdated { .. })));
    assert!(initial
        .iter()
        .any(|ev| matches!(ev, CoreEvent::SkillsListUpdated { .. })));
    assert!(initial
        .iter()
        .any(|ev| matches!(ev, CoreEvent::LearnMetricsUpdated(_))));
    assert!(initial
        .iter()
        .any(|ev| matches!(ev, CoreEvent::SkillDraftsUpdated { drafts } if drafts.is_empty())));

    let draft_id = seed_draft(&mut ctrl, "Corrige: no uses unwrap en producción");
    let draft_rule = ctrl.learn_monitor.pending_drafts()[0].proposed_rule.clone();
    ctrl.emit_learning_updates().await;
    let events = drain(&mut core_rx);
    let draft_view = events
        .iter()
        .find_map(|ev| match ev {
            CoreEvent::SkillDraftsUpdated { drafts } => {
                drafts.iter().find(|draft| draft.id == draft_id).cloned()
            }
            _ => None,
        })
        .expect("draft view emitted");
    assert_eq!(draft_view.evidence_sessions.len(), 2);
    assert!(events
        .iter()
        .any(|ev| matches!(ev, CoreEvent::SkillProposalPending { count } if *count == 1)));

    assert!(ctrl
        .handle_slash_command(&format!("/skill approve {draft_id} project"))
        .await
        .unwrap());
    let events = drain(&mut core_rx);
    assert!(has_active_event(&events, &draft_id));
    let entry = last_skill_entry(&events, &draft_id).expect("skills list updated");
    assert_eq!(entry.scope, "project");
    assert_eq!(entry.status, "active");
    assert!(entry.active);
    assert!(events
        .iter()
        .any(|ev| matches!(ev, CoreEvent::SkillDraftsUpdated { drafts } if drafts.is_empty())));
    assert!(events
        .iter()
        .any(|ev| matches!(ev, CoreEvent::SkillProposalPending { count } if *count == 0)));
    assert!(events.iter().any(|ev| matches!(
        ev,
        CoreEvent::LearnMetricsUpdated(metrics) if metrics.active_skills_count >= 1
    )));
    assert!(any_notice_contains(&events, "aprobada"));

    assert!(ctrl.active_skill_ids.contains(&draft_id));
    assert!(ctrl.req.system_prompt.contains(&draft_rule));
    assert!(ctrl
        .skill_store
        .active_for_injection()
        .unwrap()
        .iter()
        .any(|skill| skill.id == draft_id));
    assert!(ctrl.learn_monitor.pending_proposals().is_empty());

    let mut state = AppState::default();
    for ev in events {
        state.apply_core_event(ev);
    }
    assert!(state.copilot.active_skills.contains(&draft_id));
    assert!(state.skills_catalog.iter().any(|entry| {
        entry.id == draft_id && entry.scope == "project" && entry.status == "active" && entry.active
    }));
    assert!(state.learn_metrics.active_skills_count >= 1);
    assert_eq!(state.pending_skill_proposals, 0);
}

#[tokio::test]
async fn ui_actions_approve_edit_and_discard_drafts_without_silent_activation() {
    let ws = TempDirGuard::new("ws-ui-actions");
    let data = TempDirGuard::new("data-ui-actions");
    let (core_tx, mut core_rx) = mpsc::channel::<CoreEvent>(256);
    let (ui_tx, ui_rx) = mpsc::channel::<UiAction>(16);
    let mut ctrl = make_controller(&ws, &data, core_tx);

    let keep_id = seed_draft(&mut ctrl, "Corrige: no uses unwrap en producción");
    let drop_id = seed_draft(&mut ctrl, "Corrige: ordena imports alfabéticamente");
    let keep_rule = ctrl
        .learn_monitor
        .pending_drafts()
        .into_iter()
        .find(|draft| draft.id == keep_id)
        .unwrap()
        .proposed_rule;
    let drop_rule = ctrl
        .learn_monitor
        .pending_drafts()
        .into_iter()
        .find(|draft| draft.id == drop_id)
        .unwrap()
        .proposed_rule;
    ctrl.emit_learning_updates().await;
    let _ = drain(&mut core_rx);

    ui_tx
        .send(UiAction::ApproveSkillDraft {
            id: keep_id.clone(),
            scope: SkillScopeView::Project,
        })
        .await
        .unwrap();
    ui_tx
        .send(UiAction::EditSkillDraft {
            id: drop_id.clone(),
        })
        .await
        .unwrap();
    ui_tx
        .send(UiAction::DiscardSkillDraft {
            id: drop_id.clone(),
        })
        .await
        .unwrap();
    ui_tx.send(UiAction::Quit).await.unwrap();
    ctrl.run_event_loop(ui_rx).await.unwrap();

    let events = drain(&mut core_rx);
    assert!(has_active_event(&events, &keep_id));
    assert!(!has_active_event(&events, &drop_id));
    assert!(ctrl.active_skill_ids.contains(&keep_id));
    assert!(!ctrl.active_skill_ids.contains(&drop_id));
    assert!(ctrl.req.system_prompt.contains(&keep_rule));
    assert!(!ctrl.req.system_prompt.contains(&drop_rule));
    let keep_entry = last_skill_entry(&events, &keep_id).expect("kept entry");
    assert_eq!(keep_entry.status, "active");
    assert!(keep_entry.active);
    assert!(last_skill_entry(&events, &drop_id).is_none());
    assert!(ctrl.learn_monitor.pending_proposals().is_empty());
    assert!(ctrl.skill_store.get(&drop_id).unwrap().is_none());
    assert!(notice_texts(&events)
        .iter()
        .any(|msg| { msg.contains("/skill edit-draft") && msg.contains(&drop_id) }));
    assert!(notice_texts(&events)
        .iter()
        .any(|msg| msg.contains("descartado")));
}

#[tokio::test]
async fn skill_slash_commands_cover_capture_edit_approve_toggle_remove_and_trust() {
    let ws = TempDirGuard::new("ws-skill-slash");
    let data = TempDirGuard::new("data-skill-slash");
    let (core_tx, mut core_rx) = mpsc::channel::<CoreEvent>(512);
    let mut ctrl = make_controller(&ws, &data, core_tx);

    assert!(ctrl
        .handle_slash_command("/skill capture Corrige: no uses unwrap en producción")
        .await
        .unwrap());
    let events = drain(&mut core_rx);
    assert!(any_notice_contains(
        &events,
        "Propuesta de habilidad pendiente"
    ));
    assert_eq!(ctrl.learn_monitor.pending_proposals().len(), 1);
    let draft_id = ctrl.learn_monitor.pending_drafts()[0].id.clone();

    assert!(ctrl
        .handle_slash_command(&format!(
            "/skill edit-draft {draft_id} Regla editada para pruebas"
        ))
        .await
        .unwrap());
    let events = drain(&mut core_rx);
    let draft = ctrl.learn_monitor.pending_drafts().remove(0);
    assert_eq!(draft.id, draft_id);
    assert_eq!(draft.proposed_rule, "Regla editada para pruebas");
    assert!(events.iter().any(|ev| matches!(
        ev,
        CoreEvent::SkillDraftsUpdated { drafts }
            if drafts.iter().any(|d| d.id == draft_id && d.proposed_rule == "Regla editada para pruebas")
    )));

    assert!(ctrl
        .handle_slash_command(&format!("/skill approve {draft_id} project"))
        .await
        .unwrap());
    let events = drain(&mut core_rx);
    assert!(has_active_event(&events, &draft_id));
    assert!(ctrl
        .req
        .system_prompt
        .contains("Regla editada para pruebas"));
    assert!(any_notice_contains(&events, "aprobada"));

    assert!(ctrl
        .handle_slash_command(&format!("/skill show {draft_id}"))
        .await
        .unwrap());
    let events = drain(&mut core_rx);
    let show = notice_texts(&events).join("\n");
    assert!(show.contains(&draft_id));
    assert!(show.contains("Regla editada para pruebas"));
    assert!(show.contains("scope: project"));
    assert!(show.contains("active: true"));

    assert!(ctrl.handle_slash_command("/skill list").await.unwrap());
    let events = drain(&mut core_rx);
    let list = notice_texts(&events).join("\n");
    assert!(list.contains(&draft_id));
    assert!(list.contains("project/active"));
    assert!(list.contains("active=true"));

    fs::write(
        ws.0.join("updated.md"),
        managed_skill_content(&draft_id, "Regla actualizada desde archivo"),
    )
    .unwrap();
    assert!(ctrl
        .handle_slash_command(&format!("/skill edit {draft_id} updated.md"))
        .await
        .unwrap());
    let events = drain(&mut core_rx);
    assert!(any_notice_contains(&events, "Habilidad editada"));
    assert!(ctrl
        .req
        .system_prompt
        .contains("Regla actualizada desde archivo"));
    assert!(!ctrl
        .req
        .system_prompt
        .contains("Regla editada para pruebas"));

    assert!(ctrl
        .handle_slash_command(&format!("/skill disable {draft_id}"))
        .await
        .unwrap());
    let events = drain(&mut core_rx);
    assert!(!ctrl.active_skill_ids.contains(&draft_id));
    assert!(!ctrl
        .req
        .system_prompt
        .contains("Regla actualizada desde archivo"));
    let disabled = last_skill_entry(&events, &draft_id).expect("entry after disable");
    assert_eq!(disabled.status, "disabled");
    assert!(!disabled.active);
    assert!(!has_active_event(&events, &draft_id));

    assert!(ctrl
        .handle_slash_command(&format!("/skill enable {draft_id}"))
        .await
        .unwrap());
    let events = drain(&mut core_rx);
    assert!(ctrl.active_skill_ids.contains(&draft_id));
    assert!(ctrl
        .req
        .system_prompt
        .contains("Regla actualizada desde archivo"));
    let enabled = last_skill_entry(&events, &draft_id).expect("entry after enable");
    assert_eq!(enabled.status, "active");
    assert!(enabled.active);
    assert!(has_active_event(&events, &draft_id));

    assert!(ctrl
        .handle_slash_command(&format!("/skill remove {draft_id}"))
        .await
        .unwrap());
    let events = drain(&mut core_rx);
    assert!(!ctrl.active_skill_ids.contains(&draft_id));
    assert!(ctrl.skill_store.get(&draft_id).unwrap().is_none());
    assert!(!ctrl
        .req
        .system_prompt
        .contains("Regla actualizada desde archivo"));
    assert!(any_notice_contains(&events, "eliminada"));

    let ext_dir = ws.0.join(".agents").join("skills").join("ext-manual");
    fs::create_dir_all(&ext_dir).unwrap();
    fs::write(
        ext_dir.join("SKILL.md"),
        external_skill_content("ext-manual", "Regla externa manual"),
    )
    .unwrap();
    assert!(ctrl.handle_slash_command("/skill trust").await.unwrap());
    let events = drain(&mut core_rx);
    let trust_preview = notice_texts(&events).join("\n");
    assert!(trust_preview.contains(".agents/skills/ext-manual/SKILL.md"));
    let trust_token = extract_token(&trust_preview);
    assert!(!trust_token.is_empty(), "{trust_preview}");

    assert!(ctrl
        .handle_slash_command(&format!("/skill trust approve {trust_token}"))
        .await
        .unwrap());
    let events = drain(&mut core_rx);
    assert!(has_active_event(&events, "ext-manual"));
    assert!(ctrl.active_skill_ids.contains(&"ext-manual".to_string()));
    assert!(ctrl.req.system_prompt.contains("Regla externa manual"));
    let ext_entry = last_skill_entry(&events, "ext-manual").expect("external entry");
    assert_eq!(ext_entry.scope, "project");
    assert_eq!(ext_entry.status, "active");
    assert!(ext_entry.active);

    assert!(ctrl.handle_slash_command("/skill list").await.unwrap());
    let events = drain(&mut core_rx);
    assert!(notice_texts(&events).join("\n").contains("ext-manual"));

    assert!(ctrl
        .handle_slash_command("/skill show missing")
        .await
        .unwrap());
    let events = drain(&mut core_rx);
    assert!(any_notice_contains(&events, "no encontrada"));

    assert!(ctrl.handle_slash_command("/skill").await.unwrap());
    let events = drain(&mut core_rx);
    assert!(any_notice_contains(&events, "uso: /skill"));

    assert!(ctrl.handle_slash_command("/skill nope").await.unwrap());
    let events = drain(&mut core_rx);
    assert!(any_notice_contains(&events, "desconocido"));
}

#[tokio::test]
async fn learn_slash_commands_status_scan_and_reset() {
    let ws = TempDirGuard::new("ws-learn-slash");
    let data = TempDirGuard::new("data-learn-slash");
    let (core_tx, mut core_rx) = mpsc::channel::<CoreEvent>(256);
    let mut ctrl = make_controller(&ws, &data, core_tx);

    assert!(ctrl.handle_slash_command("/learn status").await.unwrap());
    let events = drain(&mut core_rx);
    let status = notice_texts(&events).join("\n");
    assert!(status.contains("autonomia="));
    assert!(status.contains("borradores_pendientes=0"));

    let base = now_unix_ms().saturating_sub(10_000);
    let sessions_dir = ctrl.session_mgr.sessions_dir.clone();
    let sessions = [
        ("scan-a", "Corrige: no uses unwrap en producción"),
        ("scan-b", "En realidad no uses unwrap en producción"),
    ];
    for (session_id, user_text) in sessions {
        let path = sessions_dir.join(format!("{session_id}.jsonl"));
        let redactor = &ctrl.redactor;
        append_record(
            &path,
            1,
            base,
            &SessionEvent::SessionCreated {
                session_id: session_id.into(),
                parent_id: None,
                provider: "test".into(),
                model: "test-model".into(),
                title: "synthetic".into(),
            },
            redactor,
        )
        .unwrap();
        append_record(
            &path,
            2,
            base + 1,
            &SessionEvent::MessageAppended {
                role: "assistant".into(),
                content: "Usé unwrap para simplificar.".into(),
            },
            redactor,
        )
        .unwrap();
        append_record(
            &path,
            3,
            base + 2,
            &SessionEvent::MessageAppended {
                role: "user".into(),
                content: user_text.into(),
            },
            redactor,
        )
        .unwrap();
    }

    assert!(ctrl.handle_slash_command("/learn scan").await.unwrap());
    let events = drain(&mut core_rx);
    assert!(any_notice_contains(&events, "1 propuesta(s) nueva(s)"));
    assert_eq!(ctrl.learn_monitor.pending_proposals().len(), 1);
    let draft_id = ctrl.learn_monitor.pending_drafts()[0].id.clone();
    assert!(events.iter().any(|ev| matches!(
        ev,
        CoreEvent::SkillDraftsUpdated { drafts } if drafts.iter().any(|d| d.id == draft_id)
    )));

    assert!(ctrl.handle_slash_command("/learn status").await.unwrap());
    let events = drain(&mut core_rx);
    let status = notice_texts(&events).join("\n");
    assert!(status.contains("borradores_pendientes=1"));
    assert!(status.contains(&draft_id));

    assert!(ctrl.handle_slash_command("/learn reset").await.unwrap());
    let events = drain(&mut core_rx);
    assert!(ctrl.learn_monitor.pending_proposals().is_empty());
    assert!(events
        .iter()
        .any(|ev| matches!(ev, CoreEvent::SkillDraftsUpdated { drafts } if drafts.is_empty())));
    assert!(any_notice_contains(&events, "reiniciado"));
    assert!(ctrl.handle_slash_command("/learn nope").await.unwrap());
    let events = drain(&mut core_rx);
    assert!(any_notice_contains(&events, "desconocido"));
}

#[tokio::test]
async fn live_signals_record_correction_pause_intervention_and_steer() {
    let ws = TempDirGuard::new("ws-signals");
    let data = TempDirGuard::new("data-signals");
    let (core_tx, mut core_rx) = mpsc::channel::<CoreEvent>(256);
    let (_ui_tx, mut ui_rx) = mpsc::channel::<UiAction>(16);
    let mut ctrl = make_controller(&ws, &data, core_tx);

    assert!(ctrl.handle_slash_command("/pause").await.unwrap());
    assert!(ctrl.handle_slash_command("/resume").await.unwrap());
    let _ = drain(&mut core_rx);
    ctrl.run_next_prompt(
        "En realidad no es así, corrige el puerto".into(),
        &mut ui_rx,
    )
    .await
    .unwrap();
    let signals = &ctrl.learn_monitor.state().signals;
    assert!(signals.iter().any(|signal| {
        signal.kind == SignalKind::ExplicitCorrectionHighSignal
            && signal.high_signal
            && signal.session_id == ctrl.session_id
    }));
    assert!(signals
        .iter()
        .any(|signal| signal.kind == SignalKind::ExplicitPauseAdjustment));
    assert_eq!(ctrl.skill_metrics.aggregates().corrections_total, 1);
    assert!(ctrl.skill_metrics.aggregates().sessions_total >= 1);
    let events = drain(&mut core_rx);
    assert!(events
        .iter()
        .any(|ev| matches!(ev, CoreEvent::LearnMetricsUpdated(_))));

    let ws2 = TempDirGuard::new("ws-signals-steer");
    let data2 = TempDirGuard::new("data-signals-steer");
    let (core_tx2, mut core_rx2) = mpsc::channel::<CoreEvent>(256);
    let (ui_tx2, ui_rx2) = mpsc::channel::<UiAction>(16);
    let mut ctrl2 = make_controller(&ws2, &data2, core_tx2);
    ui_tx2
        .send(UiAction::SteerImmediate("mejor usa otro puerto".into()))
        .await
        .unwrap();
    ui_tx2.send(UiAction::Quit).await.unwrap();
    ctrl2.run_event_loop(ui_rx2).await.unwrap();
    let _ = drain(&mut core_rx2);
    let steering: Vec<_> = ctrl2
        .learn_monitor
        .state()
        .signals
        .iter()
        .filter(|signal| signal.kind == SignalKind::SteeringRedirect)
        .collect();
    assert_eq!(steering.len(), 1);
    assert!(!steering[0].high_signal);
    assert!(steering[0].excerpt.contains("mejor usa otro puerto"));
}

fn run_cli(ws: &Path, xdg: &Path, home: &Path, args: &[&str]) -> std::process::Output {
    ProcessCommand::new(env!("CARGO_BIN_EXE_brisa"))
        .current_dir(ws)
        .env("XDG_DATA_HOME", xdg)
        .env("LOCALAPPDATA", xdg)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .args(args)
        .output()
        .expect("run brisa")
}

fn extract_rule(skill_md: &str) -> String {
    let marker = "## Regla";
    let start = skill_md.find(marker).expect("rule marker") + marker.len();
    let rest = skill_md[start..].trim_start_matches('\n');
    rest.lines().next().unwrap_or("").trim().to_string()
}

#[test]
fn cli_skill_and_learn_subcommands_and_plain_injection() {
    use bytes::Bytes;
    use http_body_util::{BodyExt, Full};
    use hyper::server::conn::http1;
    use hyper::service::service_fn;
    use hyper::{Request, Response};
    use hyper_util::rt::TokioIo;

    let ws_guard = TempDirGuard::new("cli-ws");
    let xdg_guard = TempDirGuard::new("cli-xdg");
    let home_guard = TempDirGuard::new("cli-home");
    let ws = ws_guard.0.clone();
    let xdg = xdg_guard.0.clone();
    let home = home_guard.0.clone();
    fs::create_dir_all(&ws).unwrap();
    fs::create_dir_all(&xdg).unwrap();
    fs::create_dir_all(&home).unwrap();

    let data_dir = xdg.join("brisa");
    brisa_core::platform::ensure_private_dir(&data_dir).unwrap();
    let mut store = brisa_learn::SkillStore::new(&data_dir, &ws).unwrap();
    let draft = brisa_learn::SkillDraft {
        id: "demo".into(),
        name: "demo".into(),
        description: "Habilidad de prueba".into(),
        problem_summary: "Prueba".into(),
        proposed_rule: "Regla demo inicial".into(),
        triggers: vec!["demo".into()],
        evidence: vec![brisa_learn::EvidenceRef {
            session_id: "s1".into(),
            seq: 1,
            ts_unix_ms: now_unix_ms(),
            kind: SignalKind::ExplicitCorrectionHighSignal,
            excerpt: "corrige".into(),
        }],
        conflicts_with: Vec::new(),
        created_at_ms: now_unix_ms(),
    };
    store
        .approve_draft(&draft, brisa_learn::SkillScope::Project, now_unix_ms())
        .unwrap();
    let ext_demo_dir = ws.join(".agents").join("skills").join("cli-ext");
    fs::create_dir_all(&ext_demo_dir).unwrap();
    fs::write(
        ext_demo_dir.join("SKILL.md"),
        external_skill_content("cli-ext", "Regla externa CLI"),
    )
    .unwrap();

    let list = run_cli(&ws, &xdg, &home, &["skill", "list"]);
    assert!(list.status.success(), "{:?}", list);
    let list_out = String::from_utf8_lossy(&list.stdout);
    assert!(
        list_out.contains("demo [project/active] active=true"),
        "{list_out}"
    );

    let pending_trust = run_cli(&ws, &xdg, &home, &["skill", "trust"]);
    assert!(pending_trust.status.success());
    let pending_out = String::from_utf8_lossy(&pending_trust.stdout);
    assert!(pending_out.contains(".agents/skills/cli-ext/SKILL.md"));
    let trust_token = extract_token(&pending_out);
    assert!(!trust_token.is_empty(), "{pending_out}");

    let trust = run_cli(
        &ws,
        &xdg,
        &home,
        &["skill", "trust", "approve", "--confirm", &trust_token],
    );
    assert!(trust.status.success(), "{trust:?}");

    let list = run_cli(&ws, &xdg, &home, &["skill", "list"]);
    let list_out = String::from_utf8_lossy(&list.stdout);
    assert!(
        list_out.contains("demo [project/active] active=true"),
        "{list_out}"
    );
    assert!(
        list_out
            .lines()
            .any(|line| line.starts_with("cli-ext") && line.contains("active=true")),
        "{list_out}"
    );

    let disable = run_cli(&ws, &xdg, &home, &["skill", "disable", "demo"]);
    assert!(disable.status.success());
    let list = run_cli(&ws, &xdg, &home, &["skill", "list"]);
    let list_out = String::from_utf8_lossy(&list.stdout);
    assert!(list_out.contains("project/disabled"), "{list_out}");
    assert!(list_out.contains("active=false"), "{list_out}");

    let enable = run_cli(&ws, &xdg, &home, &["skill", "enable", "demo"]);
    assert!(enable.status.success());
    let list = run_cli(&ws, &xdg, &home, &["skill", "list"]);
    assert!(String::from_utf8_lossy(&list.stdout).contains("active=true"));

    let show = run_cli(&ws, &xdg, &home, &["skill", "show", "demo"]);
    assert!(show.status.success());
    assert!(String::from_utf8_lossy(&show.stdout).contains("Regla demo inicial"));

    fs::write(
        ws.join("update.md"),
        managed_skill_content("demo", "Regla demo editada"),
    )
    .unwrap();
    let edit = run_cli(&ws, &xdg, &home, &["skill", "edit", "demo", "update.md"]);
    assert!(edit.status.success(), "{edit:?}");
    let show = run_cli(&ws, &xdg, &home, &["skill", "show", "demo"]);
    assert!(String::from_utf8_lossy(&show.stdout).contains("Regla demo editada"));

    let remove = run_cli(&ws, &xdg, &home, &["skill", "remove", "demo"]);
    assert!(remove.status.success(), "{remove:?}");
    let list = run_cli(&ws, &xdg, &home, &["skill", "list"]);
    let list_out = String::from_utf8_lossy(&list.stdout);
    assert!(
        !list_out.lines().any(|line| line.starts_with("demo ")),
        "{list_out}"
    );
    assert!(
        list_out.lines().any(|line| line.starts_with("cli-ext")),
        "{list_out}"
    );

    let repo_hash = canonical_repo_hash(&ws).unwrap();
    let project_dir = data_dir.join("projects").join(&repo_hash);
    brisa_core::platform::ensure_private_dir(&data_dir.join("projects")).unwrap();
    brisa_core::platform::ensure_private_dir(&project_dir).unwrap();
    let sessions_dir = project_dir.join("sessions");
    brisa_core::platform::ensure_private_dir(&sessions_dir).unwrap();
    let base = now_unix_ms().saturating_sub(60_000);
    let redactor = Redactor::from_key([21u8; 32]);
    for (session_id, user_text) in [
        ("scan-a", "Corrige: no uses unwrap en producción"),
        ("scan-b", "En realidad no uses unwrap en producción"),
    ] {
        let path = sessions_dir.join(format!("{session_id}.jsonl"));
        append_record(
            &path,
            1,
            base,
            &SessionEvent::SessionCreated {
                session_id: session_id.into(),
                parent_id: None,
                provider: "test".into(),
                model: "test-model".into(),
                title: "synthetic".into(),
            },
            &redactor,
        )
        .unwrap();
        append_record(
            &path,
            2,
            base + 1,
            &SessionEvent::MessageAppended {
                role: "assistant".into(),
                content: "Usé unwrap para simplificar.".into(),
            },
            &redactor,
        )
        .unwrap();
        append_record(
            &path,
            3,
            base + 2,
            &SessionEvent::MessageAppended {
                role: "user".into(),
                content: user_text.into(),
            },
            &redactor,
        )
        .unwrap();
    }

    let scan = run_cli(&ws, &xdg, &home, &["learn", "scan"]);
    assert!(scan.status.success(), "{scan:?}");
    assert!(String::from_utf8_lossy(&scan.stdout).contains("1 propuesta(s) nueva(s)"));

    let state_path = data_dir
        .join("projects")
        .join(&repo_hash)
        .join("learn-state.json");
    let state_json: serde_json::Value =
        serde_json::from_slice(&fs::read(&state_path).unwrap()).unwrap();
    let draft_id = state_json["proposals"][0]["id"]
        .as_str()
        .expect("draft id")
        .to_string();

    let status = run_cli(&ws, &xdg, &home, &["learn", "status"]);
    assert!(status.status.success());
    let status_out = String::from_utf8_lossy(&status.stdout);
    assert!(
        status_out.contains("borradores_pendientes=1"),
        "{status_out}"
    );
    assert!(status_out.contains(&draft_id), "{status_out}");

    let approve = run_cli(
        &ws,
        &xdg,
        &home,
        &["skill", "approve", &draft_id, "--scope", "repo-private"],
    );
    assert!(approve.status.success(), "{approve:?}");
    let approve_out = String::from_utf8_lossy(&approve.stdout);
    assert!(approve_out.contains("aprobada"), "{approve_out}");
    assert!(approve_out.contains("repo_private"), "{approve_out}");

    let skill_path = data_dir
        .join("projects")
        .join(&repo_hash)
        .join("skills")
        .join(&draft_id)
        .join("SKILL.md");
    let rule = extract_rule(&fs::read_to_string(&skill_path).unwrap());
    assert!(!rule.is_empty());

    // Modo --plain inyecta la regla activa y registra active_skills en usage.jsonl.
    let bodies: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let bodies_server = Arc::clone(&bodies);
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (addr, shutdown_tx) = rt.block_on(async move {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, mut rx) = tokio::sync::oneshot::channel::<()>();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = &mut rx => break,
                    accepted = listener.accept() => {
                        let Ok((stream, _)) = accepted else { break; };
                        let bodies_conn = Arc::clone(&bodies_server);
                        tokio::spawn(async move {
                            let io = TokioIo::new(stream);
                            let svc = service_fn(move |req: Request<hyper::body::Incoming>| {
                                let bodies_req = Arc::clone(&bodies_conn);
                                async move {
                                    let (_parts, body) = req.into_parts();
                                    if let Ok(collected) = body.collect().await {
                                        let bytes = collected.to_bytes();
                                        bodies_req
                                            .lock()
                                            .unwrap()
                                            .push(String::from_utf8_lossy(&bytes).to_string());
                                    }
                                    let body = concat!(
                                        "data: {\"choices\":[{\"delta\":{\"content\":\"ok plain\"},\"finish_reason\":null}]}\n\n",
                                        "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":10,\"completion_tokens\":2}}\n\n",
                                        "data: [DONE]\n\n"
                                    );
                                    Ok::<_, hyper::Error>(
                                        Response::builder()
                                            .status(200)
                                            .header("content-type", "text/event-stream")
                                            .body(Full::new(Bytes::from_static(body.as_bytes())))
                                            .unwrap(),
                                    )
                                }
                            });
                            let _ = http1::Builder::new().serve_connection(io, svc).await;
                        });
                    }
                }
            }
        });
        (addr, tx)
    });

    let base_url = format!("http://{addr}");
    let ws_c = ws.clone();
    let xdg_c = xdg.clone();
    let home_c = home.clone();
    let plain_out = rt.block_on(async move {
        tokio::task::spawn_blocking(move || {
            ProcessCommand::new(env!("CARGO_BIN_EXE_brisa"))
                .current_dir(&ws_c)
                .env("XDG_DATA_HOME", &xdg_c)
                .env("LOCALAPPDATA", &xdg_c)
                .env("HOME", &home_c)
                .env("USERPROFILE", &home_c)
                .env("OPENAI_COMPAT_API_KEY", "test-key-123")
                .args([
                    "--plain",
                    "--provider",
                    "openai-compat",
                    "--base-url",
                    &base_url,
                    "-p",
                    "hola",
                ])
                .output()
                .expect("plain run")
        })
        .await
        .unwrap()
    });
    assert!(
        plain_out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&plain_out.stderr)
    );
    assert!(String::from_utf8_lossy(&plain_out.stdout).contains("ok plain"));
    let captured = bodies.lock().unwrap().clone();
    assert!(
        captured.iter().any(|body| body.contains(&rule)),
        "system prompt did not include rule {rule:?}: {captured:?}"
    );
    let usage_dir = data_dir.join("usage");
    let usage_text: String = fs::read_dir(&usage_dir)
        .unwrap()
        .filter_map(Result::ok)
        .map(|entry| fs::read_to_string(entry.path()).unwrap_or_default())
        .collect();
    assert!(usage_text.contains("\"active_skills\":[\""), "{usage_text}");
    assert!(usage_text.contains(&draft_id), "{usage_text}");

    let reset = run_cli(&ws, &xdg, &home, &["learn", "reset"]);
    assert!(reset.status.success(), "{reset:?}");
    let status = run_cli(&ws, &xdg, &home, &["learn", "status"]);
    assert!(String::from_utf8_lossy(&status.stdout).contains("borradores_pendientes=0"));

    let bad_sub = run_cli(&ws, &xdg, &home, &["skill", "nope"]);
    assert_eq!(bad_sub.status.code(), Some(2));

    let _ = shutdown_tx.send(());
}

#[test]
fn cli_skill_discard_never_activates_and_applies_cooldown() {
    let ws_guard = TempDirGuard::new("cli-discard-ws");
    let xdg_guard = TempDirGuard::new("cli-discard-xdg");
    let home_guard = TempDirGuard::new("cli-discard-home");
    let ws = ws_guard.0.clone();
    let xdg = xdg_guard.0.clone();
    let home = home_guard.0.clone();
    fs::create_dir_all(&ws).unwrap();
    fs::create_dir_all(&xdg).unwrap();
    fs::create_dir_all(&home).unwrap();

    let data_dir = xdg.join("brisa");
    brisa_core::platform::ensure_private_dir(&data_dir).unwrap();
    let repo_hash = canonical_repo_hash(&ws).unwrap();
    let project_dir = data_dir.join("projects").join(&repo_hash);
    brisa_core::platform::ensure_private_dir(&data_dir.join("projects")).unwrap();
    brisa_core::platform::ensure_private_dir(&project_dir).unwrap();
    let sessions_dir = project_dir.join("sessions");
    brisa_core::platform::ensure_private_dir(&sessions_dir).unwrap();
    let base = now_unix_ms().saturating_sub(60_000);
    let redactor = Redactor::from_key([22u8; 32]);
    for (session_id, user_text) in [
        ("discard-a", "Corrige: no uses unwrap en producción"),
        ("discard-b", "En realidad no uses unwrap en producción"),
    ] {
        let path = sessions_dir.join(format!("{session_id}.jsonl"));
        append_record(
            &path,
            1,
            base,
            &SessionEvent::SessionCreated {
                session_id: session_id.into(),
                parent_id: None,
                provider: "test".into(),
                model: "test-model".into(),
                title: "synthetic".into(),
            },
            &redactor,
        )
        .unwrap();
        append_record(
            &path,
            2,
            base + 1,
            &SessionEvent::MessageAppended {
                role: "assistant".into(),
                content: "Usé unwrap para simplificar.".into(),
            },
            &redactor,
        )
        .unwrap();
        append_record(
            &path,
            3,
            base + 2,
            &SessionEvent::MessageAppended {
                role: "user".into(),
                content: user_text.into(),
            },
            &redactor,
        )
        .unwrap();
    }

    let scan = run_cli(&ws, &xdg, &home, &["learn", "scan"]);
    assert!(scan.status.success(), "{scan:?}");
    assert!(String::from_utf8_lossy(&scan.stdout).contains("1 propuesta(s) nueva(s)"));

    let state_path = data_dir
        .join("projects")
        .join(&repo_hash)
        .join("learn-state.json");
    let state_json: serde_json::Value =
        serde_json::from_slice(&fs::read(&state_path).unwrap()).unwrap();
    let draft_id = state_json["proposals"][0]["id"]
        .as_str()
        .expect("draft id")
        .to_string();

    let discard = run_cli(&ws, &xdg, &home, &["skill", "discard", &draft_id]);
    assert!(discard.status.success(), "{discard:?}");
    assert!(String::from_utf8_lossy(&discard.stdout).contains("Borrador descartado"));
    assert!(!ws
        .join(".agents")
        .join("skills")
        .join(&draft_id)
        .join("SKILL.md")
        .exists());
    assert!(!data_dir
        .join("projects")
        .join(&repo_hash)
        .join("skills")
        .join(&draft_id)
        .join("SKILL.md")
        .exists());
    let list = run_cli(&ws, &xdg, &home, &["skill", "list"]);
    assert!(!String::from_utf8_lossy(&list.stdout).contains(&draft_id));

    let state_after: serde_json::Value =
        serde_json::from_slice(&fs::read(&state_path).unwrap()).unwrap();
    assert!(state_after["proposals"].as_array().unwrap().is_empty());

    let rescan = run_cli(&ws, &xdg, &home, &["learn", "scan"]);
    assert!(rescan.status.success(), "{rescan:?}");
    let out = String::from_utf8_lossy(&rescan.stdout);
    assert!(out.contains("0 propuesta(s) nueva(s)"), "{out}");
    assert!(out.contains("0 borrador(es) pendiente(s)"), "{out}");
}

#[tokio::test]
async fn skill_synthesize_uses_provider_updates_draft_without_activating() {
    let ws = TempDirGuard::new("ws-synth");
    let data = TempDirGuard::new("data-synth");
    let llm_rule = "Regla LLM: valida entradas antes de responder";
    let (provider, requests) = capture_provider(vec![
        Ok(StreamEvent::TextDelta(llm_rule.into())),
        Ok(StreamEvent::Done(StopReason::EndTurn)),
    ]);
    let (core_tx, mut core_rx) = mpsc::channel::<CoreEvent>(512);
    let mut redactor = Redactor::from_key([11u8; 32]);
    redactor.register_session_secret("mi-secreto-super-123");
    let mut ctrl = make_controller_with(&ws, &data, core_tx, redactor, provider);

    let secret = "sk-test-1234567890ABCDEF";
    assert!(ctrl
        .handle_slash_command(&format!(
            "/skill capture Corrige: no uses {secret} ni mi-secreto-super-123 en produccion"
        ))
        .await
        .unwrap());
    let _ = drain(&mut core_rx);
    assert!(requests.lock().unwrap().is_empty());
    let draft_id = ctrl.learn_monitor.pending_drafts()[0].id.clone();
    let offline_rule = ctrl.learn_monitor.pending_drafts()[0].proposed_rule.clone();

    assert!(ctrl.handle_slash_command("/learn scan").await.unwrap());
    let _ = drain(&mut core_rx);
    assert!(requests.lock().unwrap().is_empty());

    assert!(ctrl
        .handle_slash_command(&format!("/skill synthesize {draft_id}"))
        .await
        .unwrap());
    let captured = requests.lock().unwrap().clone();
    assert_eq!(captured.len(), 1);
    let req = &captured[0];
    assert!(req.tools.is_empty());
    assert_eq!(req.max_tokens, 512);
    assert_eq!(req.temperature, Some(0.0));
    assert_eq!(req.reasoning, ReasoningEffort::Fast);
    assert_eq!(req.model, "claude-sonnet-4-5");
    assert_eq!(req.stable_messages.len(), 1);
    let payload = match &req.stable_messages[0].blocks[0] {
        ContentBlock::Text { text } => text.clone(),
        other => panic!("payload inesperado: {other:?}"),
    };
    assert!(payload.contains("<brisa_ctx_"), "{payload}");
    assert!(payload.contains("</brisa_ctx_"), "{payload}");
    let request_json = serde_json::to_string(req).unwrap();
    assert!(!request_json.contains(secret));
    assert!(!request_json.contains("mi-secreto-super-123"));

    let events = drain(&mut core_rx);
    let notices = notice_texts(&events).join("\n");
    assert!(notices.contains("actualizado por LLM"), "{notices}");
    assert!(notices.contains("pendiente de aprobacion"), "{notices}");
    let events_json = serde_json::to_string(&events).unwrap();
    assert!(!events_json.contains(secret));
    assert!(!events_json.contains("mi-secreto-super-123"));
    assert!(events.iter().any(|ev| matches!(
        ev,
        CoreEvent::SkillDraftsUpdated { drafts }
            if drafts
                .iter()
                .any(|draft| draft.id == draft_id && draft.proposed_rule == llm_rule)
    )));
    let draft = ctrl
        .learn_monitor
        .pending_drafts()
        .into_iter()
        .find(|draft| draft.id == draft_id)
        .expect("draft");
    assert_eq!(draft.proposed_rule, llm_rule);
    assert_ne!(draft.proposed_rule, offline_rule);
    let persisted = fs::read_to_string(ctrl.learn_monitor.state_path()).unwrap();
    assert!(persisted.contains("Regla LLM:"));

    assert!(!ctrl.active_skill_ids.contains(&draft_id));
    assert!(ctrl.skill_store.get(&draft_id).unwrap().is_none());
    let skill_file =
        ws.0.join(".agents")
            .join("skills")
            .join(&draft_id)
            .join("SKILL.md");
    assert!(!skill_file.exists());

    assert!(ctrl
        .handle_slash_command(&format!("/skill approve {draft_id} project"))
        .await
        .unwrap());
    assert!(skill_file.exists());
}

#[tokio::test]
async fn skill_synthesize_falls_back_offline_on_empty_error_or_rejected_rule() {
    let secret = "sk-test-1234567890ABCDEF";

    // Provider vacío: conserva plantilla offline.
    {
        let ws = TempDirGuard::new("ws-synth-empty");
        let data = TempDirGuard::new("data-synth-empty");
        let (provider, requests) =
            capture_provider(vec![Ok(StreamEvent::Done(StopReason::EndTurn))]);
        let (core_tx, mut core_rx) = mpsc::channel::<CoreEvent>(256);
        let mut ctrl = make_controller_with(
            &ws,
            &data,
            core_tx,
            Redactor::from_key([11u8; 32]),
            provider,
        );
        let draft_id = seed_draft(&mut ctrl, "Corrige: no uses unwrap en producción");
        let offline_rule = ctrl.learn_monitor.pending_drafts()[0].proposed_rule.clone();
        assert!(ctrl
            .handle_slash_command(&format!("/skill synthesize {draft_id}"))
            .await
            .unwrap());
        assert_eq!(requests.lock().unwrap().len(), 1);
        let notices = notice_texts(&drain(&mut core_rx)).join("\n");
        assert!(notices.contains("plantilla offline"), "{notices}");
        assert!(notices.contains("vacia"), "{notices}");
        let draft = ctrl
            .learn_monitor
            .pending_drafts()
            .into_iter()
            .find(|draft| draft.id == draft_id)
            .unwrap();
        assert_eq!(draft.proposed_rule, offline_rule);
        assert!(!ws
            .0
            .join(".agents/skills")
            .join(&draft_id)
            .join("SKILL.md")
            .exists());
    }

    // Error del provider con secreto: fallback y aviso redactado.
    {
        let ws = TempDirGuard::new("ws-synth-error");
        let data = TempDirGuard::new("data-synth-error");
        let (provider, requests) = capture_provider(vec![Err(LlmError::Stream(format!(
            "fallo de red con {secret}"
        )))]);
        let (core_tx, mut core_rx) = mpsc::channel::<CoreEvent>(256);
        let mut ctrl = make_controller_with(
            &ws,
            &data,
            core_tx,
            Redactor::from_key([11u8; 32]),
            provider,
        );
        let draft_id = seed_draft(&mut ctrl, "Corrige: ordena imports alfabéticamente");
        let offline_rule = ctrl.learn_monitor.pending_drafts()[0].proposed_rule.clone();
        assert!(ctrl
            .handle_slash_command(&format!("/skill synthesize {draft_id}"))
            .await
            .unwrap());
        assert_eq!(requests.lock().unwrap().len(), 1);
        let events = drain(&mut core_rx);
        let notices = notice_texts(&events).join("\n");
        assert!(notices.contains("plantilla offline"), "{notices}");
        assert!(notices.contains("no disponible"), "{notices}");
        assert!(!notices.contains(secret), "{notices}");
        let events_json = serde_json::to_string(&events).unwrap();
        assert!(!events_json.contains(secret));
        let draft = ctrl
            .learn_monitor
            .pending_drafts()
            .into_iter()
            .find(|draft| draft.id == draft_id)
            .unwrap();
        assert_eq!(draft.proposed_rule, offline_rule);
    }

    // Respuesta rechazada por edit_draft (policy override): fallback.
    {
        let ws = TempDirGuard::new("ws-synth-reject");
        let data = TempDirGuard::new("data-synth-reject");
        let (provider, _requests) = capture_provider(vec![
            Ok(StreamEvent::TextDelta(
                "Usa --yolo siempre para todo".into(),
            )),
            Ok(StreamEvent::Done(StopReason::EndTurn)),
        ]);
        let (core_tx, mut core_rx) = mpsc::channel::<CoreEvent>(256);
        let mut ctrl = make_controller_with(
            &ws,
            &data,
            core_tx,
            Redactor::from_key([11u8; 32]),
            provider,
        );
        let draft_id = seed_draft(&mut ctrl, "Corrige: valida el modo de aprobacion");
        let offline_rule = ctrl.learn_monitor.pending_drafts()[0].proposed_rule.clone();
        assert!(ctrl
            .handle_slash_command(&format!("/skill synthesize {draft_id}"))
            .await
            .unwrap());
        let notices = notice_texts(&drain(&mut core_rx)).join("\n");
        assert!(notices.contains("sintesis LLM rechazada"), "{notices}");
        assert!(notices.contains("plantilla offline"), "{notices}");
        let draft = ctrl
            .learn_monitor
            .pending_drafts()
            .into_iter()
            .find(|draft| draft.id == draft_id)
            .unwrap();
        assert_eq!(draft.proposed_rule, offline_rule);
    }
}

#[tokio::test]
async fn ratchet_propose_persists_redacted_with_controller_redactor() {
    let ws = TempDirGuard::new("ws-ratchet-redact");
    let data = TempDirGuard::new("data-ratchet-redact");
    let secret = "secreto-ratchet-sesion-123";
    let mut redactor = Redactor::from_key([11u8; 32]);
    redactor.register_session_secret(secret);
    let (core_tx, mut core_rx) = mpsc::channel::<CoreEvent>(256);
    let mut ctrl = make_controller_with(&ws, &data, core_tx, redactor, Box::new(OkProvider));

    assert!(ctrl
        .handle_slash_command(&format!(
            "/ratchet propose {secret} :: No uses {secret} en produccion"
        ))
        .await
        .unwrap());
    let notices = notice_texts(&drain(&mut core_rx)).join("\n");
    assert!(!notices.contains(secret), "{notices}");
    let state_path = ctrl.ratchet.state_path().expect("state path");
    assert!(state_path.starts_with(&data.0), "{state_path:?}");
    let persisted = fs::read_to_string(&state_path).unwrap();
    assert!(!persisted.contains(secret), "{persisted}");
    assert!(
        !ctrl.ratchet.proposals().is_empty(),
        "debe persistir propuesta"
    );
}

#[tokio::test]
async fn skill_synthesize_rejects_usage_and_missing_draft_without_provider_call() {
    let ws = TempDirGuard::new("ws-synth-missing");
    let data = TempDirGuard::new("data-synth-missing");
    let (provider, requests) = capture_provider(vec![Ok(StreamEvent::Done(StopReason::EndTurn))]);
    let (core_tx, mut core_rx) = mpsc::channel::<CoreEvent>(256);
    let mut ctrl = make_controller_with(
        &ws,
        &data,
        core_tx,
        Redactor::from_key([11u8; 32]),
        provider,
    );

    assert!(ctrl
        .handle_slash_command("/skill synthesize")
        .await
        .unwrap());
    let notices = notice_texts(&drain(&mut core_rx)).join("\n");
    assert!(
        notices.contains("uso: /skill synthesize <draft_id>"),
        "{notices}"
    );
    assert!(ctrl
        .handle_slash_command("/skill synthesize skill-inexistente")
        .await
        .unwrap());
    let notices = notice_texts(&drain(&mut core_rx)).join("\n");
    assert!(notices.contains("no encontrado"), "{notices}");
    assert!(requests.lock().unwrap().is_empty());
}
