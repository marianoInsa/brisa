use brisa_tui::{
    format_osc8, handle_key_event, render_ui, write_osc9_notice, ActiveModal, ActiveTab,
    ActivityItem, AlertSeverity, AppState, ColorSupport, CoreEvent, DecisionMatrixView,
    EvidenceCardView, FactoryAlert, FlowRow, HddViewState, LearnMetricsView, ProgressView,
    ProviderQuotaView, SkillDraftView, SkillEntryView, SkillScopeView, StepView,
    TerminalCapabilities, TurnMetrics, UiAction,
};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{backend::TestBackend, Terminal};

fn render_to_string(state: &AppState, width: u16, height: u16) -> String {
    let backend = TestBackend::new(width, height);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|f| render_ui(f, state)).unwrap();
    let buf = terminal.backend().buffer().clone();
    let mut out = String::new();
    for y in 0..height {
        for x in 0..width {
            out.push_str(buf[(x, y)].symbol());
        }
        out.push('\n');
    }
    out
}

#[test]
fn renders_two_tabs_and_inverted_hierarchy_in_80x24_and_140x40() {
    let mut state = AppState::default();
    state.apply_core_event(CoreEvent::TextDelta {
        delta: "Analizando crates...".into(),
    });
    state.apply_core_event(CoreEvent::QuotaUpdate(ProviderQuotaView {
        provider_id: "anthropic".into(),
        rpm_pct: 42,
        tpm_pct: 85,
        alert_429: false,
        reset_hint: "12s".into(),
    }));
    state.apply_core_event(CoreEvent::TurnSummary(TurnMetrics {
        ctx_pct: 33,
        input_tokens: 1200,
        output_tokens: 340,
        cache_read_tokens: 900,
        cache_hit_pct: 75,
        cost_usd: 0.0042,
        elapsed_ms: 420,
        requests: 1,
    }));

    let cop_80 = render_to_string(&state, 80, 24);
    assert!(cop_80.contains("[1:COPILOTO]"));
    assert!(cop_80.contains("[2:AUTONOMO]"));
    assert!(cop_80.contains("Analizando crates..."));
    assert!(cop_80.contains("Ctx:33%"));

    let cop_140 = render_to_string(&state, 140, 40);
    assert!(cop_140.contains("anthropic: RPM 42% TPM 85%"));

    // Cambiar a pestaña Autónomo con Ctrl+P conservando borrador en Copiloto.
    state.copilot.composer_draft = "borrador pendiente".into();
    let act = handle_key_event(
        &mut state,
        KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL),
    );
    assert_eq!(act, Some(UiAction::SwitchTab(ActiveTab::Autonomous)));
    assert_eq!(state.copilot.composer_draft, "borrador pendiente");

    state.apply_core_event(CoreEvent::FlowUpdate(FlowRow {
        id: "ORD-1".into(),
        worker: "impl-1".into(),
        stage: "Verify".into(),
        progress_pct: 80,
        ctx_pct: 22,
        alert: None,
    }));
    state.apply_core_event(CoreEvent::AgentActivity(ActivityItem {
        worker: "impl-1".into(),
        kind: "bash".into(),
        summary: "cargo test".into(),
    }));

    let aut_80 = render_to_string(&state, 80, 24);
    assert!(aut_80.contains("Fabrica Verification-First"));
    assert!(aut_80.contains("ORD-1"));
    assert!(aut_80.contains("Actividad de Agentes"));

    // Abrir modal Skills (Ctrl+K) y cerrar con Esc.
    assert_eq!(
        handle_key_event(
            &mut state,
            KeyEvent::new(KeyCode::Char('k'), KeyModifiers::CONTROL)
        ),
        Some(UiAction::OpenModal(ActiveModal::Skills))
    );
    let modal_str = render_to_string(&state, 80, 24);
    assert!(modal_str.contains("Gestor de Habilidades"));
    assert_eq!(
        handle_key_event(&mut state, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)),
        Some(UiAction::CloseModal)
    );
}

#[test]
fn copilot_composer_queue_steering_pause_hdd_matrix_and_tdd_badges() {
    let mut state = AppState::default();
    state.switch_tab(ActiveTab::Copilot);

    // Escribir y encolar 2 mensajes.
    for ch in "hola".chars() {
        handle_key_event(
            &mut state,
            KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE),
        );
    }
    assert_eq!(state.copilot.composer_draft, "hola");
    assert_eq!(
        handle_key_event(
            &mut state,
            KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)
        ),
        Some(UiAction::SubmitOrQueue("hola".into()))
    );
    assert_eq!(state.copilot.queued_messages, vec!["hola"]);

    // Recuperar mensaje de cola con Up cuando el composer está vacío.
    assert_eq!(
        handle_key_event(&mut state, KeyEvent::new(KeyCode::Up, KeyModifiers::NONE)),
        Some(UiAction::QueueRecovered("hola".into()))
    );
    assert_eq!(state.copilot.composer_draft, "hola");

    // Steering inmediato con Ctrl+G.
    assert_eq!(
        handle_key_event(
            &mut state,
            KeyEvent::new(KeyCode::Char('g'), KeyModifiers::CONTROL)
        ),
        Some(UiAction::SteerImmediate("hola".into()))
    );
    assert!(state.copilot.composer_draft.is_empty());

    // Pausa con Ctrl+Space.
    assert_eq!(
        handle_key_event(
            &mut state,
            KeyEvent::new(KeyCode::Char(' '), KeyModifiers::CONTROL)
        ),
        Some(UiAction::TogglePause)
    );
    assert!(state.copilot.paused);

    // Actualizar HDD, Matriz y badge TDD.
    state.apply_core_event(CoreEvent::HddUpdated(HddViewState {
        profile: "Estandar".into(),
        phase: "DIRECTION".into(),
        spec_hash_short: Some("deadbeef".into()),
        inbox_items: vec!["idea 1".into()],
        escalation_hint: None,
        backtrack_count: 0,
    }));
    state.apply_core_event(CoreEvent::DecisionMatrixUpdated(DecisionMatrixView {
        question: "Elegir parser?".into(),
        approaches: vec!["A".into(), "status_quo".into()],
        criteria: vec!["Peso".into()],
        rows: vec![vec!["OK".into(), "Bloquea".into()]],
    }));
    state.apply_core_event(CoreEvent::TddUpdated {
        badge: Some("RED".into()),
        strict: true,
        pending_amend: None,
    });

    let view_80 = render_to_string(&state, 80, 24);
    assert!(view_80.contains("[TDD: RED]"));
    assert!(view_80.contains("Estandar/DIRECTION"));
    assert!(view_80.contains("[PAUSADO]"));

    // Abrir modal HDD (Alt+H) y Matriz (Alt+M).
    assert_eq!(
        handle_key_event(
            &mut state,
            KeyEvent::new(KeyCode::Char('h'), KeyModifiers::ALT)
        ),
        Some(UiAction::OpenModal(ActiveModal::Hdd))
    );
    let hdd_modal = render_to_string(&state, 80, 24);
    assert!(hdd_modal.contains("Motor HDD y Buzon"));
    handle_key_event(&mut state, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));

    assert_eq!(
        handle_key_event(
            &mut state,
            KeyEvent::new(KeyCode::Char('m'), KeyModifiers::ALT)
        ),
        Some(UiAction::OpenModal(ActiveModal::DecisionMatrix))
    );
    let matrix_modal = render_to_string(&state, 80, 24);
    assert!(matrix_modal.contains("Matriz de Decision HDD"));
    handle_key_event(&mut state, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));

    // Progreso vivo en 80x24 (franja compacta), 140x40 (panel lateral), Alt+T y FlowRow sync.
    state.apply_core_event(CoreEvent::StepsUpdated {
        flow_id: None,
        progress: ProgressView {
            revision: 2,
            total: 3,
            done: 1,
            progress_pct: 33,
            active_title: Some("Editar parser".into()),
            steps: vec![
                StepView {
                    id: "s1".into(),
                    title: "Leer ast".into(),
                    status: "done".into(),
                    note: None,
                },
                StepView {
                    id: "s2".into(),
                    title: "Editar parser".into(),
                    status: "in_progress".into(),
                    note: None,
                },
                StepView {
                    id: "s3".into(),
                    title: "Correr tests".into(),
                    status: "pending".into(),
                    note: None,
                },
            ],
        },
    });

    let prog_80 = render_to_string(&state, 80, 24);
    assert!(prog_80.contains("[Progreso 1/3 33%]"));
    assert!(prog_80.contains("Editar parser"));

    let prog_140 = render_to_string(&state, 140, 40);
    assert!(prog_140.contains("Progreso (1/3 33%)"));
    assert!(prog_140.contains("Leer ast"));

    assert_eq!(
        handle_key_event(
            &mut state,
            KeyEvent::new(KeyCode::Char('t'), KeyModifiers::ALT)
        ),
        Some(UiAction::OpenModal(ActiveModal::Progress))
    );
    let prog_modal = render_to_string(&state, 80, 24);
    assert!(prog_modal.contains("Checklist de Progreso"));
    handle_key_event(&mut state, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));

    // Sincronización automática de FlowRow.progress_pct en [2:AUTÓNOMO].
    state.apply_core_event(CoreEvent::FlowUpdate(FlowRow {
        id: "COP-1".into(),
        worker: "w1".into(),
        stage: "Dev".into(),
        progress_pct: 0,
        ctx_pct: 15,
        alert: None,
    }));
    state.apply_core_event(CoreEvent::StepsUpdated {
        flow_id: Some("COP-1".into()),
        progress: ProgressView {
            revision: 1,
            total: 2,
            done: 1,
            progress_pct: 50,
            active_title: Some("Verificar".into()),
            steps: vec![],
        },
    });
    assert_eq!(state.autonomous.flows[0].progress_pct, 50);
}

#[test]
fn autonomous_panel_shows_evidence_card_alerts_navigation_and_sanitizes_osc() {
    let mut state = AppState::default();
    state.switch_tab(ActiveTab::Autonomous);
    state.apply_core_event(CoreEvent::StageCountsUpdated([1, 2, 1, 1, 3]));
    state.apply_core_event(CoreEvent::FlowUpdate(FlowRow {
        id: "ORD-1".into(),
        worker: "impl-1".into(),
        stage: "Decision".into(),
        progress_pct: 100,
        ctx_pct: 28,
        alert: Some("input_required".into()),
    }));
    state.apply_core_event(CoreEvent::FlowUpdate(FlowRow {
        id: "ORD-2".into(),
        worker: "impl-2".into(),
        stage: "Dev".into(),
        progress_pct: 40,
        ctx_pct: 19,
        alert: None,
    }));
    state.apply_core_event(CoreEvent::EvidenceCardUpdated {
        flow_id: "ORD-1".into(),
        card: EvidenceCardView {
            order_id: "ORD-1".into(),
            head_sha_short: "a1b2c3d".into(),
            files_changed: 3,
            lines_added: 45,
            lines_removed: 12,
            risk_zone: "auth".into(),
            e2e_passed: true,
            invariants_passed: true,
            holdout_passed: Some(true),
            mutation_survived: Some(0),
            cross_model_verdict: "approved".into(),
            trace_paths: vec!["traces/ord-1.jsonl".into()],
            protected_zones: vec!["src/auth/jwt.rs".into()],
        },
    });
    state.apply_core_event(CoreEvent::AlertRaised(FactoryAlert {
        flow_id: "ORD-1".into(),
        task_id: Some("task-1".into()),
        kind: "input_required".into(),
        severity: AlertSeverity::Critical,
        message: "confirmar cambio en auth".into(),
    }));
    state.apply_core_event(CoreEvent::AgentActivity(ActivityItem {
        worker: "impl-1".into(),
        kind: "edit".into(),
        summary: "src/auth/jwt.rs".into(),
    }));

    let view_80 = render_to_string(&state, 80, 24);
    assert!(view_80.contains("Plan:1 | Dev:2 | Verify:1 | Decision:1 | Merged:3"));
    assert!(view_80.contains("[ALERTA input_required] ORD-1"));
    assert!(view_80.contains("Tarjeta de Evidencia"));
    assert!(view_80.contains("ORD-1 @a1b2c3d (+45/-12"));

    let view_140 = render_to_string(&state, 140, 40);
    assert!(view_140.contains("Hold:OK Mut:0 | ZP:1"));

    // Abrir modal de detalle de evidencia (d), decidir (a), navegar Down, drill-down (Enter).
    assert_eq!(
        handle_key_event(
            &mut state,
            KeyEvent::new(KeyCode::Char('d'), KeyModifiers::NONE)
        ),
        Some(UiAction::OpenModal(ActiveModal::EvidenceDetail))
    );
    let ev_modal = render_to_string(&state, 80, 24);
    assert!(ev_modal.contains("Detalle de Evidencia (d)"));
    assert!(ev_modal.contains("src/auth/jwt.rs"));
    handle_key_event(&mut state, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));

    assert_eq!(
        handle_key_event(
            &mut state,
            KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE)
        ),
        Some(UiAction::DecideFlow {
            flow_id: "ORD-1".into(),
            approve: true,
        })
    );
    assert_eq!(
        handle_key_event(&mut state, KeyEvent::new(KeyCode::Down, KeyModifiers::NONE)),
        Some(UiAction::SelectFlow(1))
    );
    assert_eq!(
        handle_key_event(
            &mut state,
            KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)
        ),
        Some(UiAction::DrillDownFlow("ORD-2".into()))
    );
    assert_eq!(state.tab, ActiveTab::Copilot);
    assert_eq!(
        handle_key_event(
            &mut state,
            KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL)
        ),
        Some(UiAction::SwitchTab(ActiveTab::Autonomous))
    );

    // Shift+S solicita ToggleAutoLand sin mutar estado localmente sin Pre-Flight.
    let prev_auto = state.autonomous.auto_land;
    assert_eq!(
        handle_key_event(
            &mut state,
            KeyEvent::new(KeyCode::Char('S'), KeyModifiers::SHIFT)
        ),
        Some(UiAction::ToggleAutoLand)
    );
    assert_eq!(state.autonomous.auto_land, prev_auto);

    // Saneado anti-escape-injection en OSC 8 y OSC 9.
    let caps = TerminalCapabilities {
        color: ColorSupport::TrueColor,
        dec_2026: true,
        osc_links: true,
    };
    let osc8 = format_osc8("file:///tmp/a\x1b]52;evil", "lbl\x07\n", caps);
    assert!(!osc8.contains("\x1b]52;"));
    assert!(!osc8.contains('\n'));
    assert!(!osc8.contains('\x07'));
    let mut buf = Vec::new();
    write_osc9_notice(&mut buf, "alerta\x1b[31m\x07").expect("osc9");
    let osc9_str = String::from_utf8(buf).expect("utf8");
    assert!(!osc9_str.contains("\x1b[31m"));
}

fn draft(id: &str, name: &str, with_conflict: bool) -> SkillDraftView {
    SkillDraftView {
        id: id.into(),
        name: name.into(),
        problem_summary: format!("problema {name}"),
        proposed_rule: format!("regla {name}"),
        triggers: vec![format!("trigger-{id}")],
        evidence_sessions: vec![format!("ses-{id}-1"), format!("ses-{id}-2")],
        conflicts: if with_conflict {
            vec!["skill-prev".into()]
        } else {
            vec![]
        },
        created_at_ms: 1_700_000_000_000,
    }
}

#[test]
fn phase4_skills_events_modal_actions_and_learning_metrics() {
    let mut state = AppState::default();
    assert_eq!(state.skill_scope, SkillScopeView::Project);
    assert_eq!(SkillScopeView::Project.label(), "Proyecto");
    assert_eq!(SkillScopeView::Global.label(), "Global");
    assert_eq!(SkillScopeView::RepoPrivate.label(), "Repo-privado");
    assert_eq!(SkillScopeView::Project.cycle(), SkillScopeView::Global);
    assert_eq!(SkillScopeView::Global.cycle(), SkillScopeView::RepoPrivate);
    assert_eq!(SkillScopeView::RepoPrivate.cycle(), SkillScopeView::Project);

    let empty_80 = render_to_string(&state, 80, 24);
    assert!(empty_80.contains("Skills activas: 0"));

    state.apply_core_event(CoreEvent::ActiveSkillsUpdated {
        skills: vec!["rust".into(), "tdd".into()],
    });
    state.apply_core_event(CoreEvent::SkillsListUpdated {
        skills: vec![
            SkillEntryView {
                id: "rust".into(),
                name: "Rust Seguro".into(),
                scope: "project".into(),
                status: "active".into(),
                description: "Evitar unwrap".into(),
                active: true,
            },
            SkillEntryView {
                id: "sql".into(),
                name: "SQL".into(),
                scope: "global".into(),
                status: "needs_review".into(),
                description: "Revisar consultas".into(),
                active: false,
            },
        ],
    });
    state.apply_core_event(CoreEvent::LearnMetricsUpdated(LearnMetricsView {
        autonomy_rate_pct: 62.0,
        corrections_per_session: 0.8,
        skill_effectiveness_pct: 75.0,
        active_skills_count: 3,
        pending_drafts_count: 1,
        needs_review_count: 2,
    }));

    let copilot_80 = render_to_string(&state, 80, 24);
    assert!(copilot_80.contains("[Skills activas: rust, tdd]"));
    let copilot_140 = render_to_string(&state, 140, 40);
    assert!(copilot_140.contains("[Skills activas: rust, tdd]"));

    // Evento de borradores sincroniza pending_skill_proposals y conserva selección válida.
    let drafts = vec![draft("sk-1", "Uno", false), draft("sk-2", "Dos", true)];
    let event = CoreEvent::SkillDraftsUpdated { drafts };
    let json = serde_json::to_string(&event).expect("serialize drafts");
    let roundtrip: CoreEvent = serde_json::from_str(&json).expect("deserialize drafts");
    assert_eq!(roundtrip, event);
    state.apply_core_event(event);
    assert_eq!(state.pending_skill_proposals, 2);
    state.selected_draft = 1;
    state.apply_core_event(CoreEvent::SkillDraftsUpdated {
        drafts: vec![draft("sk-1", "Uno", false)],
    });
    assert_eq!(state.pending_skill_proposals, 1);
    assert_eq!(state.selected_draft, 0);
    state.apply_core_event(CoreEvent::SkillDraftsUpdated {
        drafts: vec![draft("sk-1", "Uno", false), draft("sk-2", "Dos", true)],
    });

    // Abrir modal Skills (Ctrl+K), render 80x24 con draft seleccionado y saneado.
    assert_eq!(
        handle_key_event(
            &mut state,
            KeyEvent::new(KeyCode::Char('k'), KeyModifiers::CONTROL)
        ),
        Some(UiAction::OpenModal(ActiveModal::Skills))
    );
    state.apply_core_event(CoreEvent::ActiveSkillsUpdated {
        skills: vec!["rust\x1b[31m".into()],
    });
    let modal_80 = render_to_string(&state, 80, 24);
    assert!(modal_80.contains("Gestor de Habilidades"));
    assert!(modal_80.contains("Alcance: [Proyecto]"));
    assert!(modal_80.contains("rust [project / active]"));
    assert!(modal_80.contains("Uno"));
    assert!(modal_80.contains("Dos"));
    assert!(modal_80.contains("Problema: problema Uno"));
    assert!(modal_80.contains("Regla propuesta: regla Uno"));
    assert!(modal_80.contains("Evidencia (session_ids): ses-sk-1-1, ses-sk-1-2"));
    assert!(modal_80.contains("[a] Aprobar [e] Editar [d] Descartar [Tab] Alcance [Esc] Cerrar"));
    assert!(!modal_80.contains('\x1b'));

    // Tab cicla alcance en estado.
    assert_eq!(
        handle_key_event(&mut state, KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE)),
        None
    );
    assert_eq!(state.skill_scope, SkillScopeView::Global);
    assert_eq!(
        handle_key_event(&mut state, KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE)),
        None
    );
    assert_eq!(state.skill_scope, SkillScopeView::RepoPrivate);
    assert_eq!(
        handle_key_event(&mut state, KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE)),
        None
    );
    assert_eq!(state.skill_scope, SkillScopeView::Project);

    // Navegación j/k/Down/Up acotada a borradores no vacíos.
    assert_eq!(
        handle_key_event(
            &mut state,
            KeyEvent::new(KeyCode::Char('j'), KeyModifiers::NONE)
        ),
        None
    );
    assert_eq!(state.selected_draft, 1);
    assert_eq!(
        handle_key_event(
            &mut state,
            KeyEvent::new(KeyCode::Char('j'), KeyModifiers::NONE)
        ),
        None
    );
    assert_eq!(state.selected_draft, 1);
    assert_eq!(
        handle_key_event(&mut state, KeyEvent::new(KeyCode::Down, KeyModifiers::NONE)),
        None
    );
    assert_eq!(state.selected_draft, 1);
    assert_eq!(
        handle_key_event(
            &mut state,
            KeyEvent::new(KeyCode::Char('k'), KeyModifiers::NONE)
        ),
        None
    );
    assert_eq!(state.selected_draft, 0);
    assert_eq!(
        handle_key_event(&mut state, KeyEvent::new(KeyCode::Up, KeyModifiers::NONE)),
        None
    );
    assert_eq!(state.selected_draft, 0);
    state.selected_draft = 1;

    let modal_conflict_80 = render_to_string(&state, 80, 24);
    assert!(modal_conflict_80.contains("Problema: problema Dos"));
    assert!(modal_conflict_80.contains("Conflictos: skill-prev"));

    // a/d/e emiten acciones del draft seleccionado con alcance actual.
    assert_eq!(
        handle_key_event(&mut state, KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE)),
        None
    );
    assert_eq!(state.skill_scope, SkillScopeView::Global);
    assert_eq!(
        handle_key_event(
            &mut state,
            KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE)
        ),
        Some(UiAction::ApproveSkillDraft {
            id: "sk-2".into(),
            scope: SkillScopeView::Global,
        })
    );
    assert_eq!(
        handle_key_event(
            &mut state,
            KeyEvent::new(KeyCode::Char('e'), KeyModifiers::NONE)
        ),
        Some(UiAction::EditSkillDraft { id: "sk-2".into() })
    );
    assert_eq!(
        handle_key_event(
            &mut state,
            KeyEvent::new(KeyCode::Char('d'), KeyModifiers::NONE)
        ),
        Some(UiAction::DiscardSkillDraft { id: "sk-2".into() })
    );

    // Con drafts vacíos, a/d/e no emiten acciones.
    state.apply_core_event(CoreEvent::SkillDraftsUpdated { drafts: vec![] });
    assert_eq!(state.selected_draft, 0);
    assert_eq!(
        handle_key_event(
            &mut state,
            KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE)
        ),
        None
    );
    assert_eq!(
        handle_key_event(
            &mut state,
            KeyEvent::new(KeyCode::Char('d'), KeyModifiers::NONE)
        ),
        None
    );
    assert_eq!(
        handle_key_event(
            &mut state,
            KeyEvent::new(KeyCode::Char('e'), KeyModifiers::NONE)
        ),
        None
    );
    assert_eq!(
        handle_key_event(&mut state, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)),
        Some(UiAction::CloseModal)
    );
    assert_eq!(state.modal, ActiveModal::None);

    // Panel Autónomo 80x24 muestra métricas de aprendizaje y modal de cuotas (q).
    state.switch_tab(ActiveTab::Autonomous);
    let aut_80 = render_to_string(&state, 80, 24);
    assert!(aut_80.contains("autonomia 62%"));
    assert!(aut_80.contains("correcciones/sesion 0.80"));
    assert!(aut_80.contains("Efectividad habilidades 75%"));
    assert!(aut_80.contains("activas 3"));
    assert!(aut_80.contains("pendientes 1"));
    assert!(aut_80.contains("needs_review 2"));

    assert_eq!(
        handle_key_event(
            &mut state,
            KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE)
        ),
        Some(UiAction::OpenModal(ActiveModal::Quotas))
    );
    let quota_modal_80 = render_to_string(&state, 80, 24);
    assert!(quota_modal_80.contains("Detalle de Cuotas y Metricas"));
    assert!(quota_modal_80.contains("autonomia 62%"));
    assert!(quota_modal_80.contains("needs_review 2"));
    assert_eq!(
        handle_key_event(&mut state, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)),
        Some(UiAction::CloseModal)
    );
}
