//! Fábrica Autónoma Verification-First (`KB-040`, `ADR-010`, `RF-034..038`).

pub mod babysit;
pub mod evidence;
pub mod mise;
pub mod playbooks;
pub mod preflight;
pub mod protected_zones;
pub mod stages;

pub use babysit::{
    sanitize_external_pr_comment, validate_babysit_git_command, validate_no_shell_interpolation,
    BabysitRunner, BabysitStage,
};
pub use evidence::{
    CoordinatorNoWriteGate, EvidenceArtifact, FactoryRole, MAX_EVIDENCE_ARTIFACT_BYTES,
};
pub use mise::{
    evaluate_schedule_clauses, stage_and_promote_orders, BacklogAdapter, BacklogItem,
    LocalMarkdownBacklogAdapter, MiseSnapshot, PlannedOrder, ProviderQuotaBrief,
    ScheduledSkillDecl,
};
pub use playbooks::{
    contiguous_green_shipping_prefix, route_playbook, ModelFallbackTracker, PlaybookKind,
    PrStackItem, RoleModelBudget, RoleRoutingConfig,
};
pub use preflight::{
    AutoLandMode, FactoryCircuitBreaker, PreFlightGate, PreFlightInput, PreFlightVerdict,
};
pub use protected_zones::ProtectedZonesPolicy;
pub use stages::{FactoryOrder, FactoryStage};
