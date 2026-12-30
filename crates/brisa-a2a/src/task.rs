//! Máquina de estados de tareas A2A, historial acotado y broadcast SSE sin polling (`KB-021`, `OPT-004`).

use crate::card::EvidenceArtifact;
use crate::error::A2aError;
use crate::jsonrpc::{A2aArtifact, A2aMessage, TaskStatusView, TaskStreamEvent};
use crate::TaskState;
use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::{broadcast, watch, RwLock};

const MAX_EVENT_HISTORY_PER_TASK: usize = 256;
const MAX_TASKS_IN_STORE: usize = 512;
const MAX_MESSAGES_PER_TASK: usize = 128;
const MAX_ARTIFACTS_PER_TASK: usize = 64;

#[derive(Debug, Clone)]
pub struct SequencedTaskEvent {
    pub event_id: u64,
    pub event: TaskStreamEvent,
}

#[derive(Debug, Clone)]
pub struct TaskRecord {
    pub id: String,
    pub context_id: String,
    pub state: TaskState,
    pub status_message: Option<String>,
    pub messages: Vec<A2aMessage>,
    pub artifacts: Vec<A2aArtifact>,
    pub evidence: Option<EvidenceArtifact>,
    pub updated_at_unix: u64,
}

impl TaskRecord {
    pub fn to_status_view(&self) -> TaskStatusView {
        TaskStatusView {
            id: self.id.clone(),
            context_id: self.context_id.clone(),
            state: self.state,
            status_message: self.status_message.clone(),
            artifacts: self.artifacts.clone(),
            evidence: self.evidence.clone(),
        }
    }
}

struct TaskEntry {
    record: TaskRecord,
    history: VecDeque<SequencedTaskEvent>,
    tx: broadcast::Sender<SequencedTaskEvent>,
    cancel_tx: watch::Sender<bool>,
}

/// Almacén concurrente de tareas A2A dirigido por eventos (`0%` CPU en reposo).
#[derive(Clone)]
pub struct TaskStore {
    inner: Arc<RwLock<BTreeMap<String, TaskEntry>>>,
    seq: Arc<AtomicU64>,
}

impl Default for TaskStore {
    fn default() -> Self {
        Self::new()
    }
}

impl TaskStore {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(RwLock::new(BTreeMap::new())),
            seq: Arc::new(AtomicU64::new(1)),
        }
    }

    pub async fn create_or_append_message(
        &self,
        task_id: Option<String>,
        context_id: Option<String>,
        message: A2aMessage,
    ) -> Result<(TaskRecord, watch::Receiver<bool>), A2aError> {
        let mut map = self.inner.write().await;
        if let Some(tid) = task_id {
            if let Some(entry) = map.get_mut(&tid) {
                if entry.record.state.is_terminal() {
                    return Err(A2aError::InvalidStateTransition(format!(
                        "tarea '{tid}' ya está en estado terminal {:?}",
                        entry.record.state
                    )));
                }
                if entry.record.messages.len() >= MAX_MESSAGES_PER_TASK {
                    return Err(A2aError::PayloadTooLarge(
                        "límite de mensajes por tarea alcanzado".into(),
                    ));
                }
                entry.record.messages.push(message);
                entry.record.updated_at_unix = now_unix();
                let rx = entry.cancel_tx.subscribe();
                return Ok((entry.record.clone(), rx));
            }
            let ctx = context_id.unwrap_or_else(|| format!("ctx-{tid}"));
            return Ok(self.insert_new_task(&mut map, tid, ctx, message));
        }

        let seq = self.seq.fetch_add(1, Ordering::Relaxed);
        let tid = format!("task-{seq}");
        let ctx = context_id.unwrap_or_else(|| format!("ctx-{seq}"));
        Ok(self.insert_new_task(&mut map, tid, ctx, message))
    }

    fn insert_new_task(
        &self,
        map: &mut BTreeMap<String, TaskEntry>,
        tid: String,
        ctx: String,
        message: A2aMessage,
    ) -> (TaskRecord, watch::Receiver<bool>) {
        let (tx, _) = broadcast::channel(128);
        let (cancel_tx, cancel_rx) = watch::channel(false);
        let record = TaskRecord {
            id: tid.clone(),
            context_id: ctx.clone(),
            state: TaskState::Submitted,
            status_message: None,
            messages: vec![message],
            artifacts: Vec::new(),
            evidence: None,
            updated_at_unix: now_unix(),
        };
        let mut history = VecDeque::new();
        let ev_id = self.seq.fetch_add(1, Ordering::Relaxed);
        history.push_back(SequencedTaskEvent {
            event_id: ev_id,
            event: TaskStreamEvent::StatusUpdate {
                task_id: tid.clone(),
                context_id: ctx,
                state: TaskState::Submitted,
                message: None,
                r#final: false,
            },
        });
        if map.len() >= MAX_TASKS_IN_STORE {
            if let Some(evict_id) = map
                .iter()
                .filter(|(_, e)| e.record.state.is_terminal())
                .min_by_key(|(_, e)| e.record.updated_at_unix)
                .map(|(k, _)| k.clone())
            {
                map.remove(&evict_id);
            }
        }
        map.insert(
            tid,
            TaskEntry {
                record: record.clone(),
                history,
                tx,
                cancel_tx,
            },
        );
        (record, cancel_rx)
    }

    pub async fn transition_state(
        &self,
        task_id: &str,
        next_state: TaskState,
        message: Option<String>,
    ) -> Result<TaskRecord, A2aError> {
        let mut map = self.inner.write().await;
        let entry = map
            .get_mut(task_id)
            .ok_or_else(|| A2aError::TaskNotFound(task_id.to_string()))?;

        if entry.record.state.is_terminal() {
            return Err(A2aError::InvalidStateTransition(format!(
                "no se puede transicionar desde estado terminal {:?}",
                entry.record.state
            )));
        }
        entry.record.state = next_state;
        entry.record.status_message = message.clone();
        entry.record.updated_at_unix = now_unix();
        if next_state == TaskState::Canceled {
            let _ = entry.cancel_tx.send(true);
        }

        let seq_ev = SequencedTaskEvent {
            event_id: self.seq.fetch_add(1, Ordering::Relaxed),
            event: TaskStreamEvent::StatusUpdate {
                task_id: entry.record.id.clone(),
                context_id: entry.record.context_id.clone(),
                state: next_state,
                message,
                r#final: next_state.is_terminal(),
            },
        };
        push_and_broadcast(entry, seq_ev);
        Ok(entry.record.clone())
    }

    pub async fn add_artifact(&self, task_id: &str, artifact: A2aArtifact) -> Result<(), A2aError> {
        artifact.enforce_budget()?;
        let mut map = self.inner.write().await;
        let entry = map
            .get_mut(task_id)
            .ok_or_else(|| A2aError::TaskNotFound(task_id.to_string()))?;
        if entry.record.artifacts.len() >= MAX_ARTIFACTS_PER_TASK {
            return Err(A2aError::PayloadTooLarge(
                "límite de artifacts por tarea alcanzado".into(),
            ));
        }
        entry.record.artifacts.push(artifact.clone());
        entry.record.updated_at_unix = now_unix();
        let seq_ev = SequencedTaskEvent {
            event_id: self.seq.fetch_add(1, Ordering::Relaxed),
            event: TaskStreamEvent::ArtifactUpdate {
                task_id: entry.record.id.clone(),
                artifact,
            },
        };
        push_and_broadcast(entry, seq_ev);
        Ok(())
    }

    pub async fn set_evidence(
        &self,
        task_id: &str,
        evidence: EvidenceArtifact,
    ) -> Result<(), A2aError> {
        evidence
            .validate_budget_str()
            .map_err(A2aError::PayloadTooLarge)?;
        let mut map = self.inner.write().await;
        let entry = map
            .get_mut(task_id)
            .ok_or_else(|| A2aError::TaskNotFound(task_id.to_string()))?;
        entry.record.evidence = Some(evidence.clone());
        entry.record.updated_at_unix = now_unix();
        let seq_ev = SequencedTaskEvent {
            event_id: self.seq.fetch_add(1, Ordering::Relaxed),
            event: TaskStreamEvent::EvidenceUpdate {
                task_id: entry.record.id.clone(),
                evidence,
            },
        };
        push_and_broadcast(entry, seq_ev);
        Ok(())
    }

    pub async fn get(&self, task_id: &str) -> Result<TaskRecord, A2aError> {
        let map = self.inner.read().await;
        map.get(task_id)
            .map(|e| e.record.clone())
            .ok_or_else(|| A2aError::TaskNotFound(task_id.to_string()))
    }

    pub async fn subscribe(
        &self,
        task_id: &str,
        last_event_id: Option<u64>,
    ) -> Result<
        (
            Vec<SequencedTaskEvent>,
            broadcast::Receiver<SequencedTaskEvent>,
            bool,
        ),
        A2aError,
    > {
        let map = self.inner.read().await;
        let entry = map
            .get(task_id)
            .ok_or_else(|| A2aError::TaskNotFound(task_id.to_string()))?;
        let replay: Vec<SequencedTaskEvent> = entry
            .history
            .iter()
            .filter(|ev| last_event_id.map(|id| ev.event_id > id).unwrap_or(true))
            .cloned()
            .collect();
        let rx = entry.tx.subscribe();
        let is_terminal = entry.record.state.is_terminal();
        Ok((replay, rx, is_terminal))
    }
}

fn push_and_broadcast(entry: &mut TaskEntry, ev: SequencedTaskEvent) {
    if entry.history.len() >= MAX_EVENT_HISTORY_PER_TASK {
        entry.history.pop_front();
    }
    entry.history.push_back(ev.clone());
    let _ = entry.tx.send(ev);
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
