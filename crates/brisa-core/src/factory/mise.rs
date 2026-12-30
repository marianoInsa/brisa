//! Snapshot `mise.json`, staging `orders-next.json -> orders.json`, `schedule:` y adaptadores de backlog (`ADR-010`, `RF-034`).

use crate::factory::evidence::FactoryRole;
use crate::factory::playbooks::PlaybookKind;
use crate::isolation::{AdmissionDecision, AdmissionRequest, PreWriteAdmissionGate};
use crate::platform::{atomic_write_private, ensure_private_dir};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BacklogItem {
    pub id: String,
    pub title: String,
    pub done: bool,
    #[serde(default)]
    pub labels: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderQuotaBrief {
    pub provider_id: String,
    pub rpm_pct: u8,
    pub tpm_pct: u8,
    pub alert_429: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduledSkillDecl {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MiseSnapshot {
    pub generated_at_unix: u64,
    #[serde(default)]
    pub backlog_items: Vec<BacklogItem>,
    #[serde(default)]
    pub active_workers: Vec<String>,
    #[serde(default)]
    pub active_worktrees: Vec<String>,
    #[serde(default)]
    pub provider_quotas: Vec<ProviderQuotaBrief>,
    #[serde(default)]
    pub recent_failures: u32,
    #[serde(default)]
    pub registered_skills: Vec<ScheduledSkillDecl>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannedOrder {
    pub order_id: String,
    pub title: String,
    pub skill_id: String,
    pub branch_name: String,
    pub playbook: PlaybookKind,
    pub assigned_role: FactoryRole,
    #[serde(default)]
    pub target_paths: Vec<String>,
    #[serde(default)]
    pub serialized_after: Vec<String>,
}

/// Evalúa cláusulas `schedule:` declarativas sobre `mise.json` sin consumir tokens LLM (`ADR-010`).
pub fn evaluate_schedule_clauses(mise: &MiseSnapshot) -> Vec<String> {
    let mut selected = Vec::new();
    let has_pending_backlog = mise.backlog_items.iter().any(|i| !i.done);

    for skill in &mise.registered_skills {
        let Some(ref cond) = skill.schedule else {
            continue;
        };
        let norm = cond.trim().to_ascii_lowercase();
        let matched = match norm.as_str() {
            "always" => true,
            "backlog_ready" => has_pending_backlog,
            "idle" => mise.active_workers.is_empty(),
            "failures_present" => mise.recent_failures > 0,
            _ if norm.starts_with("failures>=") => norm
                .strip_prefix("failures>=")
                .and_then(|n| n.trim().parse::<u32>().ok())
                .map(|min_f| mise.recent_failures >= min_f)
                .unwrap_or(false),
            _ => false,
        };
        if matched {
            selected.push(skill.id.clone());
        }
    }
    selected
}

/// Flujo atómico `mise.json -> orders-next.json -> validación determinística -> orders.json` (`ADR-010`).
pub fn stage_and_promote_orders(
    factory_dir: &Path,
    mise: &MiseSnapshot,
    orders: &[PlannedOrder],
    admission: &mut PreWriteAdmissionGate,
) -> Result<Vec<PlannedOrder>, String> {
    ensure_private_dir(factory_dir).map_err(|e| e.to_string())?;

    for q in &mise.provider_quotas {
        if q.alert_429 || q.rpm_pct >= 95 || q.tpm_pct >= 95 {
            return Err(format!(
                "cuota agotada en '{}': RPM {}% TPM {}% 429={}",
                q.provider_id, q.rpm_pct, q.tpm_pct, q.alert_429
            ));
        }
    }

    let skill_ids: BTreeSet<&str> = mise
        .registered_skills
        .iter()
        .map(|s| s.id.as_str())
        .collect();
    let mut seen_orders = BTreeSet::new();
    let mut seen_branches = BTreeSet::new();

    for ord in orders {
        if ord.order_id.trim().is_empty() || !seen_orders.insert(ord.order_id.as_str()) {
            return Err(format!("order_id inválido o duplicado: '{}'", ord.order_id));
        }
        if ord.branch_name.trim().is_empty() || !seen_branches.insert(ord.branch_name.as_str()) {
            return Err(format!(
                "granularidad violada (1 tarea = 1 rama): '{}'",
                ord.branch_name
            ));
        }
        if !skill_ids.contains(ord.skill_id.as_str()) {
            return Err(format!(
                "habilidad '{}' no registrada en mise.json",
                ord.skill_id
            ));
        }
        if !ord.target_paths.is_empty() && !ord.assigned_role.can_write_source() {
            return Err(format!(
                "rol {:?} no puede recibir órdenes con escritura en '{}'",
                ord.assigned_role, ord.order_id
            ));
        }
    }

    let mise_bytes = serde_json::to_vec_pretty(mise).map_err(|e| e.to_string())?;
    atomic_write_private(&factory_dir.join("mise.json"), &mise_bytes).map_err(|e| e.to_string())?;

    let next_bytes = serde_json::to_vec_pretty(orders).map_err(|e| e.to_string())?;
    atomic_write_private(&factory_dir.join("orders-next.json"), &next_bytes)
        .map_err(|e| e.to_string())?;

    let mut promoted = Vec::with_capacity(orders.len());
    for ord in orders {
        let mut cloned = ord.clone();
        match admission.try_admit(AdmissionRequest {
            order_id: ord.order_id.clone(),
            target_paths: ord.target_paths.clone(),
            read_only: !ord.assigned_role.can_write_source(),
        }) {
            AdmissionDecision::Admitted => {}
            AdmissionDecision::Serialized { blocked_by, .. } => {
                cloned.serialized_after = blocked_by;
            }
        }
        promoted.push(cloned);
    }

    let final_bytes = serde_json::to_vec_pretty(&promoted).map_err(|e| e.to_string())?;
    atomic_write_private(&factory_dir.join("orders.json"), &final_bytes)
        .map_err(|e| e.to_string())?;
    Ok(promoted)
}

/// Contrato pluggable de adaptadores de backlog (`sync`, `add`, `done`, `edit`) (`ADR-010`).
pub trait BacklogAdapter {
    fn sync(&self) -> Result<Vec<BacklogItem>, String>;
    fn add(&self, id: &str, title: &str) -> Result<(), String>;
    fn done(&self, id: &str) -> Result<(), String>;
    fn edit(&self, id: &str, new_title: &str) -> Result<(), String>;
}

/// Adaptador local sobre archivo Markdown (`todos.md`) sin acoplar `brisa-core` a APIs externas.
#[derive(Debug, Clone)]
pub struct LocalMarkdownBacklogAdapter {
    path: std::path::PathBuf,
}

impl LocalMarkdownBacklogAdapter {
    pub fn new(path: impl Into<std::path::PathBuf>) -> Self {
        Self { path: path.into() }
    }

    fn write_items(&self, items: &[BacklogItem]) -> Result<(), String> {
        let mut out = String::new();
        for item in items {
            let mark = if item.done { "x" } else { " " };
            out.push_str(&format!("- [{mark}] `{}` {}\n", item.id, item.title));
        }
        atomic_write_private(&self.path, out.as_bytes()).map_err(|e| e.to_string())
    }
}

impl BacklogAdapter for LocalMarkdownBacklogAdapter {
    fn sync(&self) -> Result<Vec<BacklogItem>, String> {
        if !self.path.exists() {
            return Ok(Vec::new());
        }
        let raw = fs::read_to_string(&self.path).map_err(|e| e.to_string())?;
        let mut items = Vec::new();
        for line in raw.lines() {
            let trimmed = line.trim();
            let (done, rest) = if let Some(r) = trimmed.strip_prefix("- [x] ") {
                (true, r)
            } else if let Some(r) = trimmed.strip_prefix("- [ ] ") {
                (false, r)
            } else {
                continue;
            };
            if let Some(after_tick) = rest.strip_prefix('`') {
                if let Some((id, title)) = after_tick.split_once('`') {
                    items.push(BacklogItem {
                        id: id.trim().to_string(),
                        title: title.trim().to_string(),
                        done,
                        labels: Vec::new(),
                    });
                }
            }
        }
        Ok(items)
    }

    fn add(&self, id: &str, title: &str) -> Result<(), String> {
        let mut items = self.sync()?;
        if items.iter().any(|i| i.id == id) {
            return Err(format!("ítem '{id}' ya existe en backlog"));
        }
        items.push(BacklogItem {
            id: id.to_string(),
            title: title.to_string(),
            done: false,
            labels: Vec::new(),
        });
        self.write_items(&items)
    }

    fn done(&self, id: &str) -> Result<(), String> {
        let mut items = self.sync()?;
        let item = items
            .iter_mut()
            .find(|i| i.id == id)
            .ok_or_else(|| format!("ítem '{id}' no encontrado"))?;
        item.done = true;
        self.write_items(&items)
    }

    fn edit(&self, id: &str, new_title: &str) -> Result<(), String> {
        let mut items = self.sync()?;
        let item = items
            .iter_mut()
            .find(|i| i.id == id)
            .ok_or_else(|| format!("ítem '{id}' no encontrado"))?;
        item.title = new_title.to_string();
        self.write_items(&items)
    }
}
