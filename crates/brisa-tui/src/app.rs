//! Estado de aplicación TUI (`AppState`), eventos del núcleo y comandos UI (`ADR-003`, `ADR-008`, `DP-021`).

use serde::{Deserialize, Serialize};

/// Pestañas superiores de modo (`DP-021`: estrictamente 2 pestañas).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ActiveTab {
    #[default]
    Copilot,
    Autonomous,
}

impl ActiveTab {
    pub const fn toggle(self) -> Self {
        match self {
            Self::Copilot => Self::Autonomous,
            Self::Autonomous => Self::Copilot,
        }
    }
}

/// Modales bajo demanda (`DP-021`: Skills `Ctrl+K`, Cuotas `q`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ActiveModal {
    #[default]
    None,
    Skills,
    Quotas,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderQuotaView {
    pub provider_id: String,
    pub rpm_pct: u8,
    pub tpm_pct: u8,
    pub alert_429: bool,
    pub reset_hint: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlowRow {
    pub id: String,
    pub worker: String,
    pub stage: String,
    pub progress_pct: u8,
    pub ctx_pct: u8,
    pub alert: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivityItem {
    pub worker: String,
    pub kind: String,
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TurnMetrics {
    pub ctx_pct: u8,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_hit_pct: u8,
    pub cost_usd: f64,
    pub elapsed_ms: u64,
    pub requests: u32,
}

impl Default for TurnMetrics {
    fn default() -> Self {
        Self {
            ctx_pct: 0,
            input_tokens: 0,
            output_tokens: 0,
            cache_read_tokens: 0,
            cache_hit_pct: 0,
            cost_usd: 0.0,
            elapsed_ms: 0,
            requests: 0,
        }
    }
}

/// Eventos enviados por el núcleo hacia la capa TUI / `--plain` / `--json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum CoreEvent {
    TextDelta { delta: String },
    ReasoningDelta { delta: String },
    ToolStatus { name: String, state: String },
    TurnSummary(TurnMetrics),
    QuotaUpdate(ProviderQuotaView),
    FlowUpdate(FlowRow),
    AgentActivity(ActivityItem),
    SkillProposalPending { count: usize },
    StatusNotice { message: String },
}

/// Acciones emitidas por la TUI hacia el controlador del núcleo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiAction {
    Quit,
    SubmitOrQueue(String),
    SteerImmediate(String),
    TogglePause,
    ToggleAutoLand,
    SwitchTab(ActiveTab),
    OpenModal(ActiveModal),
    CloseModal,
    ToggleActivityFilter,
}

#[derive(Debug, Clone, Default)]
pub struct CopilotState {
    pub transcript: Vec<String>,
    pub streaming_line: String,
    pub reasoning_line: String,
    pub active_tool: Option<String>,
    pub composer_draft: String,
    pub queued_messages: Vec<String>,
    pub paused: bool,
    pub active_skills: Vec<String>,
    pub hdd_profile: String,
    pub tdd_badge: Option<String>,
    pub scroll_offset: u16,
}

#[derive(Debug, Clone, Default)]
pub struct AutonomousState {
    pub auto_land: bool,
    pub stage_counts: [usize; 5], // Plan, Dev, Verify, Decision, Merged
    pub flows: Vec<FlowRow>,
    pub selected_flow: usize,
    pub activity_feed: Vec<ActivityItem>,
    pub filter_to_selected: bool,
    pub autonomy_pct: u8,
}

#[derive(Debug, Clone)]
pub struct AppState {
    pub tab: ActiveTab,
    pub modal: ActiveModal,
    pub copilot: CopilotState,
    pub autonomous: AutonomousState,
    pub metrics: TurnMetrics,
    pub quotas: Vec<ProviderQuotaView>,
    pub pending_skill_proposals: usize,
    pub status_banner: Option<String>,
    pub dirty: bool,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            tab: ActiveTab::Copilot,
            modal: ActiveModal::None,
            copilot: CopilotState {
                hdd_profile: "Rapido".into(),
                ..Default::default()
            },
            autonomous: AutonomousState::default(),
            metrics: TurnMetrics::default(),
            quotas: Vec::new(),
            pending_skill_proposals: 0,
            status_banner: None,
            dirty: false,
        }
    }
}

impl AppState {
    pub fn apply_core_event(&mut self, ev: CoreEvent) {
        match ev {
            CoreEvent::TextDelta { delta } => {
                self.copilot.streaming_line.push_str(&delta);
            }
            CoreEvent::ReasoningDelta { delta } => {
                self.copilot.reasoning_line.push_str(&delta);
            }
            CoreEvent::ToolStatus { name, state } => {
                if state == "done" {
                    self.copilot.active_tool = None;
                } else {
                    self.copilot.active_tool = Some(format!("{name}: {state}"));
                }
            }
            CoreEvent::TurnSummary(m) => {
                if !self.copilot.streaming_line.is_empty() {
                    let line = std::mem::take(&mut self.copilot.streaming_line);
                    self.copilot.transcript.push(line);
                }
                self.copilot.reasoning_line.clear();
                self.copilot.active_tool = None;
                self.metrics = m;
            }
            CoreEvent::QuotaUpdate(q) => {
                if let Some(existing) = self
                    .quotas
                    .iter_mut()
                    .find(|x| x.provider_id == q.provider_id)
                {
                    *existing = q;
                } else {
                    self.quotas.push(q);
                }
            }
            CoreEvent::FlowUpdate(flow) => {
                if let Some(existing) = self.autonomous.flows.iter_mut().find(|f| f.id == flow.id) {
                    *existing = flow;
                } else {
                    self.autonomous.flows.push(flow);
                }
            }
            CoreEvent::AgentActivity(item) => {
                self.autonomous.activity_feed.push(item);
                if self.autonomous.activity_feed.len() > 200 {
                    self.autonomous.activity_feed.remove(0);
                }
            }
            CoreEvent::SkillProposalPending { count } => {
                self.pending_skill_proposals = count;
            }
            CoreEvent::StatusNotice { message } => {
                self.status_banner = Some(message);
            }
        }
        self.dirty = true;
    }

    pub fn switch_tab(&mut self, tab: ActiveTab) {
        self.tab = tab;
        self.dirty = true;
    }

    pub fn toggle_tab(&mut self) {
        self.tab = self.tab.toggle();
        self.dirty = true;
    }
}
