//! Capa de interfaz en terminal reactiva y modos `--plain`/`--json` (`ADR-003`, `ADR-008`).

pub mod app;
pub mod event_loop;
pub mod layout;
pub mod sink;
pub mod terminal;

pub use app::{
    ActiveModal, ActiveTab, ActivityItem, AlertSeverity, AppState, AutonomousState, CopilotState,
    CoreEvent, DecisionMatrixView, EvidenceCardView, FactoryAlert, FlowRow, HddViewState,
    LearnMetricsView, ProgressView, ProviderQuotaView, SkillDraftView, SkillEntryView,
    SkillScopeView, StepView, TurnMetrics, UiAction,
};
pub use event_loop::{handle_key_event, run_reactive_loop};
pub use layout::render_ui;
pub use sink::{JsonSink, PlainSink, UiSink};
pub use terminal::{
    format_osc8, write_osc9_notice, ColorSupport, TerminalCapabilities, TerminalGuard,
};

/// Dimensiones mínimas garantizadas de terminal (`RNF-005`).
pub const MIN_COLS: u16 = 80;
pub const MIN_ROWS: u16 = 24;

/// Vista activa en modo TUI interactivo (compatibilidad base).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ActiveView {
    #[default]
    Copilot,
    Panel,
    Skills,
}

impl ActiveView {
    /// Alterna entre Copiloto y Panel Autónomo (`Ctrl+P`).
    pub const fn toggle_copilot_panel(self) -> Self {
        match self {
            Self::Copilot => Self::Panel,
            Self::Panel | Self::Skills => Self::Copilot,
        }
    }
}

/// Modo de salida del binario CLI (`DP-003`, `RF-023`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OutputMode {
    #[default]
    Tui,
    Plain,
    Json,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggles_between_copilot_and_panel() {
        let view = ActiveView::default();
        assert_eq!(view, ActiveView::Copilot);
        let toggled = view.toggle_copilot_panel();
        assert_eq!(toggled, ActiveView::Panel);
        assert_eq!(toggled.toggle_copilot_panel(), ActiveView::Copilot);
    }
}
