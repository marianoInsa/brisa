use brisa_tui::{
    handle_key_event, render_ui, ActiveModal, ActiveTab, ActivityItem, AppState, CoreEvent,
    DecisionMatrixView, FlowRow, HddViewState, ProviderQuotaView, TurnMetrics, UiAction,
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
}
