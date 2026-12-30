use brisa_tui::{
    handle_key_event, render_ui, ActiveModal, ActiveTab, ActivityItem, AppState, CoreEvent,
    FlowRow, ProviderQuotaView, TurnMetrics, UiAction,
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
