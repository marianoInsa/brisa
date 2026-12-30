//! Tablero de 5 etapas y compuerta dura "Sin Verificación, No Hay Merge" (`ADR-010`, `RF-035`).

use crate::factory::evidence::EvidenceArtifact;
use crate::factory::playbooks::PlaybookKind;
use crate::factory::protected_zones::ProtectedZonesPolicy;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FactoryStage {
    ToPlan,
    InDev,
    InVerification,
    AwaitingDecision,
    Merged,
}

impl FactoryStage {
    pub const fn index(self) -> usize {
        match self {
            Self::ToPlan => 0,
            Self::InDev => 1,
            Self::InVerification => 2,
            Self::AwaitingDecision => 3,
            Self::Merged => 4,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::ToPlan => "Por Planificar",
            Self::InDev => "En Desarrollo",
            Self::InVerification => "En Verificacion",
            Self::AwaitingDecision => "Esperando Decision",
            Self::Merged => "Integrado",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FactoryOrder {
    pub id: String,
    pub title: String,
    pub branch_name: String,
    pub playbook: PlaybookKind,
    pub stage: FactoryStage,
    pub current_head_sha: String,
    pub target_paths: Vec<String>,
    pub touched_paths: Vec<String>,
    pub evidence: Option<EvidenceArtifact>,
    pub requires_human_decision: bool,
    pub protected_zone_hits: Vec<String>,
    pub consecutive_failures: u32,
}

impl FactoryOrder {
    pub fn new(
        id: impl Into<String>,
        title: impl Into<String>,
        branch_name: impl Into<String>,
        playbook: PlaybookKind,
        head_sha: impl Into<String>,
        target_paths: Vec<String>,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            branch_name: branch_name.into(),
            playbook,
            stage: FactoryStage::ToPlan,
            current_head_sha: head_sha.into(),
            target_paths,
            touched_paths: Vec::new(),
            evidence: None,
            requires_human_decision: false,
            protected_zone_hits: Vec::new(),
            consecutive_failures: 0,
        }
    }

    pub fn start_dev(&mut self, head_sha: impl Into<String>) -> Result<(), String> {
        if self.stage != FactoryStage::ToPlan {
            return Err(format!(
                "solo se puede iniciar desarrollo desde ToPlan (actual: {:?})",
                self.stage
            ));
        }
        self.current_head_sha = head_sha.into();
        self.stage = FactoryStage::InDev;
        Ok(())
    }

    pub fn submit_for_verification(
        &mut self,
        head_sha: impl Into<String>,
        touched_paths: Vec<String>,
    ) -> Result<(), String> {
        if self.stage != FactoryStage::InDev {
            return Err(format!(
                "solo se puede enviar a verificación desde InDev (actual: {:?})",
                self.stage
            ));
        }
        self.current_head_sha = head_sha.into();
        self.touched_paths = touched_paths;
        self.evidence = None;
        self.stage = FactoryStage::InVerification;
        Ok(())
    }

    pub fn attach_evidence(&mut self, ev: EvidenceArtifact) -> Result<(), String> {
        if self.stage != FactoryStage::InVerification {
            return Err(format!(
                "solo se puede adjuntar evidencia en InVerification (actual: {:?})",
                self.stage
            ));
        }
        ev.validate_budget_str()?;
        if ev.order_id != self.id {
            return Err(format!(
                "evidencia de otra orden: '{}' != '{}'",
                ev.order_id, self.id
            ));
        }
        if !ev.matches_head(&self.current_head_sha) {
            return Err(format!(
                "evidencia obsoleta: head_sha '{}' != HEAD actual '{}'",
                ev.head_sha, self.current_head_sha
            ));
        }
        self.evidence = Some(ev);
        Ok(())
    }

    pub fn advance_to_decision(&mut self, zones: &ProtectedZonesPolicy) -> Result<(), String> {
        if self.stage != FactoryStage::InVerification {
            return Err(format!(
                "Sin Verificación, No Hay Decisión: etapa actual {:?}",
                self.stage
            ));
        }
        let Some(ref ev) = self.evidence else {
            return Err("bloqueado: falta EvidenceArtifact verificado".into());
        };
        if ev.order_id != self.id {
            return Err("bloqueado: EvidenceArtifact pertenece a otra orden".into());
        }
        if !ev.matches_head(&self.current_head_sha) {
            return Err("bloqueado: EvidenceArtifact no coincide con el HEAD exacto".into());
        }
        if !ev.is_verification_green() {
            return Err("bloqueado: verificación no está en verde".into());
        }

        let hits = zones.matched_paths(&self.touched_paths);
        self.requires_human_decision = !hits.is_empty();
        self.protected_zone_hits = hits;
        self.stage = FactoryStage::AwaitingDecision;
        Ok(())
    }

    /// Compuerta dura "Sin Verificación, No Hay Merge" (`ADR-010`).
    pub fn merge(
        &mut self,
        human_approved: bool,
        auto_land_approved: bool,
        zones: &ProtectedZonesPolicy,
    ) -> Result<(), String> {
        if self.stage != FactoryStage::AwaitingDecision {
            return Err(format!(
                "Sin Verificación, No Hay Merge: etapa actual {:?} (requiere AwaitingDecision)",
                self.stage
            ));
        }
        let Some(ref ev) = self.evidence else {
            return Err("merge bloqueado: falta EvidenceArtifact".into());
        };
        if ev.order_id != self.id {
            return Err("merge bloqueado: EvidenceArtifact pertenece a otra orden".into());
        }
        if !ev.matches_head(&self.current_head_sha) {
            return Err(
                "merge bloqueado: el PATCH cambió tras la verificación (HEAD distinto)".into(),
            );
        }
        if !ev.is_verification_green() {
            return Err("merge bloqueado: evidencia de verificación fallida".into());
        }

        let hits = zones.matched_paths(&self.touched_paths);
        if !hits.is_empty() && !human_approved {
            self.protected_zone_hits = hits;
            self.requires_human_decision = true;
            return Err(
                "merge bloqueado: toca Zonas Protegidas; requiere aprobación humana explícita"
                    .into(),
            );
        }
        if !human_approved && !auto_land_approved {
            return Err(
                "merge bloqueado: requiere aprobación humana o auto-land habilitado".into(),
            );
        }

        self.stage = FactoryStage::Merged;
        Ok(())
    }

    /// Invalida evidencia previa ante cualquier edición posterior del parche (`ADR-010`).
    pub fn on_patch_mutated(&mut self, new_head_sha: impl Into<String>) {
        if self.stage == FactoryStage::Merged {
            return;
        }
        self.current_head_sha = new_head_sha.into();
        self.evidence = None;
        if matches!(
            self.stage,
            FactoryStage::InVerification | FactoryStage::AwaitingDecision
        ) {
            self.stage = FactoryStage::InDev;
        }
    }
}
