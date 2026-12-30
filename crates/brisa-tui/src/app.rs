//! Estado de aplicación TUI (`AppState`), eventos del núcleo y comandos UI (`ADR-003`, `ADR-008`, `DP-021`).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Pestañas superiores de modo (`DP-021`: estrictamente 2 pestañas).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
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

/// Modales bajo demanda (`DP-021`: Skills `Ctrl+K`, Cuotas `q`, HDD `Alt+H`, Matriz `Alt+M`, Progreso `Alt+T`, Evidencia `d`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ActiveModal {
    #[default]
    None,
    Skills,
    Quotas,
    Hdd,
    DecisionMatrix,
    Progress,
    EvidenceDetail,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvidenceCardView {
    pub order_id: String,
    pub head_sha_short: String,
    pub files_changed: usize,
    pub lines_added: usize,
    pub lines_removed: usize,
    pub risk_zone: String,
    pub e2e_passed: bool,
    pub invariants_passed: bool,
    #[serde(default)]
    pub holdout_passed: Option<bool>,
    #[serde(default)]
    pub mutation_survived: Option<u32>,
    pub cross_model_verdict: String,
    #[serde(default)]
    pub trace_paths: Vec<String>,
    #[serde(default)]
    pub protected_zones: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertSeverity {
    Warning,
    Critical,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FactoryAlert {
    pub flow_id: String,
    #[serde(default)]
    pub task_id: Option<String>,
    pub kind: String,
    pub severity: AlertSeverity,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepView {
    pub id: String,
    pub title: String,
    pub status: String,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ProgressView {
    pub revision: u64,
    pub total: usize,
    pub done: usize,
    pub progress_pct: u8,
    pub active_title: Option<String>,
    pub steps: Vec<StepView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HddViewState {
    pub profile: String,
    pub phase: String,
    pub spec_hash_short: Option<String>,
    pub inbox_items: Vec<String>,
    pub escalation_hint: Option<String>,
    pub backtrack_count: u32,
}

impl Default for HddViewState {
    fn default() -> Self {
        Self {
            profile: "Rapido".into(),
            phase: "DESCRIBE".into(),
            spec_hash_short: None,
            inbox_items: Vec::new(),
            escalation_hint: None,
            backtrack_count: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecisionMatrixView {
    pub question: String,
    pub approaches: Vec<String>,
    pub criteria: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

/// Alcance de una habilidad (`ADR-005`, `ADR-008`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillScopeView {
    #[default]
    Project,
    Global,
    RepoPrivate,
}

impl SkillScopeView {
    pub const fn label(&self) -> &'static str {
        match self {
            Self::Project => "Proyecto",
            Self::Global => "Global",
            Self::RepoPrivate => "Repo-privado",
        }
    }

    pub const fn cycle(self) -> Self {
        match self {
            Self::Project => Self::Global,
            Self::Global => Self::RepoPrivate,
            Self::RepoPrivate => Self::Project,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SkillDraftView {
    pub id: String,
    pub name: String,
    pub problem_summary: String,
    pub proposed_rule: String,
    pub triggers: Vec<String>,
    pub evidence_sessions: Vec<String>,
    pub conflicts: Vec<String>,
    pub created_at_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SkillEntryView {
    pub id: String,
    pub name: String,
    pub scope: String,
    pub status: String,
    pub description: String,
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct LearnMetricsView {
    pub autonomy_rate_pct: f32,
    pub corrections_per_session: f32,
    pub skill_effectiveness_pct: f32,
    pub active_skills_count: usize,
    pub pending_drafts_count: usize,
    pub needs_review_count: usize,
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
    TextDelta {
        delta: String,
    },
    ReasoningDelta {
        delta: String,
    },
    ToolStatus {
        name: String,
        state: String,
    },
    TurnSummary(TurnMetrics),
    QuotaUpdate(ProviderQuotaView),
    FlowUpdate(FlowRow),
    AgentActivity(ActivityItem),
    SkillProposalPending {
        count: usize,
    },
    SkillDraftsUpdated {
        drafts: Vec<SkillDraftView>,
    },
    SkillsListUpdated {
        skills: Vec<SkillEntryView>,
    },
    ActiveSkillsUpdated {
        skills: Vec<String>,
    },
    LearnMetricsUpdated(LearnMetricsView),
    StatusNotice {
        message: String,
    },
    QueueUpdated {
        queued: Vec<String>,
    },
    SteerApplied {
        skipped_tools: usize,
        moved_to_bg: Vec<String>,
    },
    PauseChanged {
        paused: bool,
    },
    BusyChanged {
        busy: bool,
    },
    HddUpdated(HddViewState),
    DecisionMatrixUpdated(DecisionMatrixView),
    TddUpdated {
        badge: Option<String>,
        strict: bool,
        pending_amend: Option<String>,
    },
    StepsUpdated {
        flow_id: Option<String>,
        progress: ProgressView,
    },
    StageCountsUpdated([usize; 5]),
    EvidenceCardUpdated {
        flow_id: String,
        card: EvidenceCardView,
    },
    AlertRaised(FactoryAlert),
    AlertCleared {
        flow_id: String,
    },
    AutoLandStatusChanged {
        enabled: bool,
        reason: Option<String>,
    },
    CircuitBreakerUpdated {
        open: bool,
        reason: Option<String>,
    },
    TabChanged(ActiveTab),
}

/// Acciones emitidas por la TUI hacia el controlador del núcleo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiAction {
    Quit,
    SubmitOrQueue(String),
    SteerImmediate(String),
    QueueRecovered(String),
    TogglePause,
    ToggleAutoLand,
    SwitchTab(ActiveTab),
    OpenModal(ActiveModal),
    CloseModal,
    ToggleActivityFilter,
    CycleHddProfile,
    DispatchPlan,
    ApproveTddPrompt(bool),
    SelectFlow(usize),
    DrillDownFlow(String),
    DecideFlow { flow_id: String, approve: bool },
    ApproveSkillDraft { id: String, scope: SkillScopeView },
    DiscardSkillDraft { id: String },
    EditSkillDraft { id: String },
}

#[derive(Debug, Clone, Default)]
pub struct CopilotState {
    pub transcript: Vec<String>,
    pub streaming_line: String,
    pub reasoning_line: String,
    pub active_tool: Option<String>,
    pub composer_draft: String,
    pub composer_cursor: usize,
    pub queued_messages: Vec<String>,
    pub paused: bool,
    pub agent_busy: bool,
    pub active_skills: Vec<String>,
    pub hdd: HddViewState,
    pub decision_matrix: Option<DecisionMatrixView>,
    pub progress: ProgressView,
    pub tdd_badge: Option<String>,
    pub tdd_strict: bool,
    pub tdd_pending_amend: Option<String>,
    pub scroll_offset: u16,
}

#[derive(Debug, Clone, Default)]
pub struct AutonomousState {
    pub auto_land: bool,
    pub stage_counts: [usize; 5], // Plan, Dev, Verify, Decision, Merged
    pub flows: Vec<FlowRow>,
    pub flow_progress: BTreeMap<String, ProgressView>,
    pub evidence_cards: BTreeMap<String, EvidenceCardView>,
    pub alerts: Vec<FactoryAlert>,
    pub circuit_breaker_open: bool,
    pub circuit_breaker_reason: Option<String>,
    pub pending_osc9_alert: Option<String>,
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
    pub skill_drafts: Vec<SkillDraftView>,
    pub skills_catalog: Vec<SkillEntryView>,
    pub selected_draft: usize,
    pub skill_scope: SkillScopeView,
    pub learn_metrics: LearnMetricsView,
    pub status_banner: Option<String>,
    pub dirty: bool,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            tab: ActiveTab::Copilot,
            modal: ActiveModal::None,
            copilot: CopilotState::default(),
            autonomous: AutonomousState::default(),
            metrics: TurnMetrics::default(),
            quotas: Vec::new(),
            pending_skill_proposals: 0,
            skill_drafts: Vec::new(),
            skills_catalog: Vec::new(),
            selected_draft: 0,
            skill_scope: SkillScopeView::default(),
            learn_metrics: LearnMetricsView::default(),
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
            CoreEvent::SkillDraftsUpdated { drafts } => {
                self.pending_skill_proposals = drafts.len();
                self.skill_drafts = drafts;
                if self.skill_drafts.is_empty() {
                    self.selected_draft = 0;
                } else {
                    self.selected_draft = self.selected_draft.min(self.skill_drafts.len() - 1);
                }
            }
            CoreEvent::SkillsListUpdated { skills } => {
                self.skills_catalog = skills;
            }
            CoreEvent::ActiveSkillsUpdated { skills } => {
                self.copilot.active_skills = skills;
            }
            CoreEvent::LearnMetricsUpdated(metrics) => {
                self.learn_metrics = metrics;
            }
            CoreEvent::StatusNotice { message } => {
                self.status_banner = Some(message);
            }
            CoreEvent::QueueUpdated { queued } => {
                self.copilot.queued_messages = queued;
            }
            CoreEvent::SteerApplied {
                skipped_tools,
                moved_to_bg,
            } => {
                let bg = if moved_to_bg.is_empty() {
                    String::new()
                } else {
                    format!(" | bg: {}", moved_to_bg.join(", "))
                };
                self.status_banner = Some(format!(
                    "Steer aplicado (omitidas {skipped_tools} tools{bg})"
                ));
            }
            CoreEvent::PauseChanged { paused } => {
                self.copilot.paused = paused;
            }
            CoreEvent::BusyChanged { busy } => {
                self.copilot.agent_busy = busy;
            }
            CoreEvent::HddUpdated(hdd) => {
                self.copilot.hdd = hdd;
            }
            CoreEvent::DecisionMatrixUpdated(matrix) => {
                self.copilot.decision_matrix = Some(matrix);
            }
            CoreEvent::TddUpdated {
                badge,
                strict,
                pending_amend,
            } => {
                self.copilot.tdd_badge = badge;
                self.copilot.tdd_strict = strict;
                self.copilot.tdd_pending_amend = pending_amend;
            }
            CoreEvent::StepsUpdated { flow_id, progress } => {
                if let Some(fid) = flow_id {
                    if let Some(flow) = self.autonomous.flows.iter_mut().find(|f| f.id == fid) {
                        flow.progress_pct = progress.progress_pct;
                    }
                    self.autonomous.flow_progress.insert(fid, progress);
                } else {
                    self.copilot.progress = progress;
                }
            }
            CoreEvent::StageCountsUpdated(counts) => {
                self.autonomous.stage_counts = counts;
            }
            CoreEvent::EvidenceCardUpdated { flow_id, card } => {
                self.autonomous.evidence_cards.insert(flow_id, card);
            }
            CoreEvent::AlertRaised(alert) => {
                if alert.severity == AlertSeverity::Critical {
                    let clean_kind: String =
                        alert.kind.chars().filter(|c| !c.is_control()).collect();
                    let clean_flow: String =
                        alert.flow_id.chars().filter(|c| !c.is_control()).collect();
                    let clean_msg: String =
                        alert.message.chars().filter(|c| !c.is_control()).collect();
                    self.autonomous.pending_osc9_alert =
                        Some(format!("[{clean_kind}] {clean_flow}: {clean_msg}"));
                }
                if let Some(existing) = self
                    .autonomous
                    .alerts
                    .iter_mut()
                    .find(|a| a.flow_id == alert.flow_id && a.kind == alert.kind)
                {
                    *existing = alert;
                } else {
                    self.autonomous.alerts.push(alert);
                }
            }
            CoreEvent::AlertCleared { flow_id } => {
                self.autonomous.alerts.retain(|a| a.flow_id != flow_id);
            }
            CoreEvent::AutoLandStatusChanged { enabled, reason } => {
                self.autonomous.auto_land = enabled;
                if let Some(msg) = reason {
                    self.status_banner = Some(msg);
                }
            }
            CoreEvent::CircuitBreakerUpdated { open, reason } => {
                self.autonomous.circuit_breaker_open = open;
                self.autonomous.circuit_breaker_reason = reason.clone();
                if open {
                    self.autonomous.auto_land = false;
                    let msg = reason.unwrap_or_else(|| "Circuit Breaker abierto".into());
                    let clean: String = msg.chars().filter(|c| !c.is_control()).collect();
                    self.autonomous.pending_osc9_alert = Some(clean.clone());
                    self.status_banner = Some(clean);
                }
            }
            CoreEvent::TabChanged(tab) => {
                self.tab = tab;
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
