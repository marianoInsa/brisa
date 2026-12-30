//! Monitor continuo en vivo con persistencia atómica de `learn-state.json` (`KB-026`).

use crate::error::LearnError;
use crate::extractor::{scan_sessions_dir, FrictionSignal};
use crate::grouper::{
    learn_state_lock_path, load_learn_state, load_learn_state_unlocked,
    remove_learn_state_unlocked, save_learn_state_unlocked, LearnState, SkillProposal,
    DEFAULT_WINDOW_DAYS,
};
use crate::private_fs::ensure_private_state_parents;
use crate::skill_parser::ActiveSkill;
use crate::skill_store::SkillStore;
use crate::synthesizer::{
    apply_draft_override, draft_from_proposal, draft_override_from_draft, merge_draft_edit,
    DraftEdit, SkillDraft, SynthHook,
};
use brisa_core::platform::{canonical_repo_hash, FileLockGuard};
use brisa_core::security::Redactor;
use std::path::{Path, PathBuf};
use std::time::Duration;

const LOCK_TIMEOUT: Duration = Duration::from_secs(5);

/// Monitor incremental de fricción por proyecto/repositorio.
pub struct LearnMonitor {
    brisa_data_dir: PathBuf,
    repo_hash: String,
    workspace_root: PathBuf,
    global_skills_dir: Option<PathBuf>,
    redactor: Redactor,
    state: LearnState,
    window_days: u32,
}

impl LearnMonitor {
    pub fn new(
        brisa_data_dir: impl Into<PathBuf>,
        workspace_root: &Path,
        redactor: Redactor,
    ) -> Result<Self, LearnError> {
        let brisa_data_dir = brisa_data_dir.into();
        let repo_hash = canonical_repo_hash(workspace_root)?;
        let state_path = state_path_for(&brisa_data_dir, &repo_hash);
        let state = load_learn_state(&state_path)?;
        Ok(Self {
            brisa_data_dir,
            repo_hash,
            workspace_root: workspace_root.to_path_buf(),
            global_skills_dir: None,
            redactor,
            state,
            window_days: DEFAULT_WINDOW_DAYS,
        })
    }

    /// Inyecta la ruta configurable de habilidades globales (`~/.agents/skills` por defecto).
    pub fn with_global_skills_dir(mut self, dir: Option<PathBuf>) -> Self {
        self.global_skills_dir = dir;
        self
    }

    pub fn with_window_days(mut self, days: u32) -> Self {
        self.window_days = days;
        self
    }

    pub fn repo_hash(&self) -> &str {
        &self.repo_hash
    }

    pub fn window_days(&self) -> u32 {
        self.window_days
    }

    pub fn state_path(&self) -> PathBuf {
        state_path_for(&self.brisa_data_dir, &self.repo_hash)
    }

    pub fn state(&self) -> &LearnState {
        &self.state
    }

    pub fn pending_proposals(&self) -> &[SkillProposal] {
        self.state.pending_proposals()
    }

    pub fn brisa_data_dir(&self) -> &Path {
        &self.brisa_data_dir
    }

    pub fn workspace_root(&self) -> &Path {
        &self.workspace_root
    }

    pub fn global_skills_dir(&self) -> Option<&Path> {
        self.global_skills_dir.as_deref()
    }

    /// Construye el gestor de habilidades con la misma configuración de rutas.
    pub fn skill_store(&self) -> Result<SkillStore, LearnError> {
        match &self.global_skills_dir {
            Some(dir) => {
                SkillStore::new_with_global_dir(&self.brisa_data_dir, &self.workspace_root, dir)
            }
            None => SkillStore::new(&self.brisa_data_dir, &self.workspace_root),
        }
    }

    /// Borradores pendientes con ediciones humanas aplicadas (síntesis offline).
    pub fn pending_drafts(&self) -> Vec<SkillDraft> {
        self.pending_drafts_with(None)
    }

    pub fn pending_drafts_with(&self, synth: Option<SynthHook<'_>>) -> Vec<SkillDraft> {
        let mut drafts: Vec<SkillDraft> = self
            .state
            .proposals
            .iter()
            .map(|proposal| {
                let draft = draft_from_proposal(proposal, &self.redactor, synth);
                match self.state.draft_overrides.get(&proposal.id) {
                    Some(edit) => apply_draft_override(draft, edit),
                    None => draft,
                }
            })
            .collect();
        drafts.sort_by(|a, b| a.id.cmp(&b.id));
        drafts
    }

    fn lock_state(&self) -> Result<FileLockGuard, LearnError> {
        ensure_private_state_parents(&self.state_path())?;
        Ok(FileLockGuard::acquire(
            &learn_state_lock_path(&self.state_path()),
            LOCK_TIMEOUT,
        )?)
    }

    fn reload_state_locked(&mut self) -> Result<(), LearnError> {
        self.state = load_learn_state_unlocked(&self.state_path())?;
        Ok(())
    }

    /// Edita y persiste un borrador pendiente validado (sin activarlo).
    pub fn edit_draft(
        &mut self,
        draft_id: &str,
        edit: DraftEdit,
        _now_unix_ms: u64,
    ) -> Result<SkillDraft, LearnError> {
        let _lock = self.lock_state()?;
        self.reload_state_locked()?;
        let proposal = self
            .state
            .proposals
            .iter()
            .find(|proposal| proposal.id == draft_id)
            .cloned()
            .ok_or_else(|| LearnError::NotFound(format!("borrador {draft_id}")))?;
        let base = draft_from_proposal(&proposal, &self.redactor, None);
        let base = match self.state.draft_overrides.get(draft_id) {
            Some(existing) => apply_draft_override(base, existing),
            None => base,
        };
        let updated = merge_draft_edit(&base, &edit, &self.redactor)?;
        self.state
            .draft_overrides
            .insert(draft_id.to_string(), draft_override_from_draft(&updated));
        save_learn_state_unlocked(&self.state_path(), &self.state)?;
        Ok(updated)
    }

    /// Descarta un borrador (cooldown 30 días) y limpia ediciones pendientes.
    pub fn discard_draft(&mut self, draft_id: &str, now_unix_ms: u64) -> Result<bool, LearnError> {
        self.dismiss_proposal(draft_id, now_unix_ms)
    }

    /// Retira una propuesta tras aprobación humana explícita (sin cooldown).
    pub fn remove_pending_proposal(&mut self, proposal_id: &str) -> Result<bool, LearnError> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_millis() as u64)
            .unwrap_or(0);
        self.remove_pending_proposal_at(proposal_id, now)
    }

    /// Retira una propuesta aprobada registrando la firma con timestamp determinista.
    pub fn remove_pending_proposal_at(
        &mut self,
        proposal_id: &str,
        now_ms: u64,
    ) -> Result<bool, LearnError> {
        let _lock = self.lock_state()?;
        self.reload_state_locked()?;
        let removed = self.state.take_proposal_at(proposal_id, now_ms).is_some();
        if removed {
            save_learn_state_unlocked(&self.state_path(), &self.state)?;
        }
        Ok(removed)
    }

    /// Libera la supresión de firmas de una skill eliminada o desactivada.
    pub fn forget_approved_for_skill(&mut self, skill_id: &str) -> Result<usize, LearnError> {
        let _lock = self.lock_state()?;
        self.reload_state_locked()?;
        let removed = self.state.forget_approved_for_skill(skill_id);
        if removed > 0 {
            save_learn_state_unlocked(&self.state_path(), &self.state)?;
        }
        Ok(removed)
    }

    /// Libera una firma aprobada específica para permitir re-proponerla.
    pub fn forget_approved_signature(&mut self, signature: &str) -> Result<bool, LearnError> {
        let _lock = self.lock_state()?;
        self.reload_state_locked()?;
        let removed = self.state.forget_approved_signature(signature);
        if removed {
            save_learn_state_unlocked(&self.state_path(), &self.state)?;
        }
        Ok(removed)
    }

    /// Ingiere una señal en vivo; devuelve la propuesta si cruza el umbral en esta llamada.
    pub fn record_signal(
        &mut self,
        signal: FrictionSignal,
        now_unix_ms: u64,
    ) -> Result<Option<SkillProposal>, LearnError> {
        let new_proposals = self.ingest(&[signal], now_unix_ms)?;
        Ok(new_proposals.into_iter().next())
    }

    /// Ingiere un lote de señales (retrospectivas o en vivo) y devuelve propuestas nuevas.
    pub fn observe(
        &mut self,
        signals: &[FrictionSignal],
        now_unix_ms: u64,
    ) -> Result<Vec<SkillProposal>, LearnError> {
        self.ingest(signals, now_unix_ms)
    }

    /// Combina análisis retrospectivo read-only con ingestión en el estado local.
    pub fn scan_sessions_and_record(
        &mut self,
        sessions_dir: &Path,
        now_unix_ms: u64,
    ) -> Result<Vec<SkillProposal>, LearnError> {
        let signals =
            scan_sessions_dir(sessions_dir, now_unix_ms, self.window_days, &self.redactor)?;
        self.observe(&signals, now_unix_ms)
    }

    /// Descarta una propuesta pendiente (cooldown 30 días) y persiste el estado.
    pub fn dismiss_proposal(
        &mut self,
        proposal_id: &str,
        now_unix_ms: u64,
    ) -> Result<bool, LearnError> {
        let _lock = self.lock_state()?;
        self.reload_state_locked()?;
        let dismissed = self.state.dismiss_proposal(proposal_id, now_unix_ms);
        if dismissed {
            save_learn_state_unlocked(&self.state_path(), &self.state)?;
        }
        Ok(dismissed)
    }

    /// Borra el estado completo del proyecto (`/learn reset`).
    pub fn reset(&mut self) -> Result<(), LearnError> {
        let _lock = self.lock_state()?;
        remove_learn_state_unlocked(&self.state_path())?;
        self.state = LearnState::default();
        Ok(())
    }

    fn ingest(
        &mut self,
        signals: &[FrictionSignal],
        now_unix_ms: u64,
    ) -> Result<Vec<SkillProposal>, LearnError> {
        let _lock = self.lock_state()?;
        self.reload_state_locked()?;
        let skills = self.load_skills()?;
        let new_proposals = self.state.ingest_signals(
            signals,
            now_unix_ms,
            self.window_days,
            &skills,
            &self.redactor,
        );
        save_learn_state_unlocked(&self.state_path(), &self.state)?;
        Ok(new_proposals)
    }

    fn load_skills(&self) -> Result<Vec<ActiveSkill>, LearnError> {
        self.skill_store()?.active_for_injection()
    }
}

fn state_path_for(brisa_data_dir: &Path, repo_hash: &str) -> PathBuf {
    brisa_data_dir
        .join("projects")
        .join(repo_hash)
        .join("learn-state.json")
}
