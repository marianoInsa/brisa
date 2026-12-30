//! *Cognitive Pipelining* (`MAX_COGNITIVE_FLOWS = 2`) y sugerencia de escalamiento (`ADR-009`, `DP-018`).

use super::{HddError, HddPhase, HddProfile};
use crate::security::ProtectedZonesPolicy;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

pub const MAX_COGNITIVE_FLOWS: usize = 2;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CognitivePipeline {
    active: BTreeMap<String, HddPhase>,
}

impl Default for CognitivePipeline {
    fn default() -> Self {
        Self::new()
    }
}

impl CognitivePipeline {
    pub fn new() -> Self {
        Self {
            active: BTreeMap::new(),
        }
    }

    pub fn register_or_update(&mut self, id: &str, phase: HddPhase) -> Result<(), HddError> {
        if phase.is_terminal() {
            self.active.remove(id);
            return Ok(());
        }
        if !self.active.contains_key(id) && self.active.len() >= MAX_COGNITIVE_FLOWS {
            return Err(HddError::PipelineFull(format!(
                "tope duro de {MAX_COGNITIVE_FLOWS} flujos cognitivos simultáneos alcanzado"
            )));
        }
        self.active.insert(id.to_string(), phase);
        Ok(())
    }

    pub fn active_count(&self) -> usize {
        self.active.len()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HddEscalationHint {
    pub recommended_profile: HddProfile,
    pub reason: String,
}

/// Sugerencia no intrusiva de escalamiento desde `Rápido` (`DP-018`).
pub fn suggest_hdd_escalation(
    profile: HddProfile,
    touched_paths: &[PathBuf],
    protected_zones: &dyn ProtectedZonesPolicy,
) -> Option<HddEscalationHint> {
    if profile != HddProfile::Fast {
        return None;
    }
    for p in touched_paths {
        if let Some(zone) = protected_zones.is_protected(p) {
            return Some(HddEscalationHint {
                recommended_profile: HddProfile::Deep,
                reason: format!("cambio toca zona protegida ({zone}); sugiere Alt+H -> Profundo"),
            });
        }
    }
    if touched_paths.len() >= 3 {
        return Some(HddEscalationHint {
            recommended_profile: HddProfile::Standard,
            reason: format!(
                "cambio multi-archivo ({} archivos); sugiere Alt+H -> Estandar",
                touched_paths.len()
            ),
        });
    }
    None
}
