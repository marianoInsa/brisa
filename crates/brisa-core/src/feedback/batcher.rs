//! Loteador priorizado `P0..P3` acotado a `NOTE_BATCH_BUDGET_BYTES` (`6144` bytes, `ADR-004`).

use crate::events::NOTE_BATCH_BUDGET_BYTES;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum NotePriority {
    P0 = 0, // Errores críticos / bloqueos
    P1 = 1, // Stale reads / fallos parse-only
    P2 = 2, // Resoluciones Ok / cambios relevantes
    P3 = 3, // Informativos
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedbackNote {
    pub priority: NotePriority,
    pub key: String,
    pub text: String,
}

/// Acumula notas deduplicadas por `key` y emite un lote priorizado `<= 6144` bytes.
#[derive(Debug, Default)]
pub struct NoteBatcher {
    pending: BTreeMap<String, (NotePriority, u64, String)>,
    seq: u64,
}

impl NoteBatcher {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, note: FeedbackNote) {
        self.seq += 1;
        let seq = self.seq;
        match self.pending.get(&note.key) {
            Some((existing_prio, _, _)) if *existing_prio < note.priority => {}
            _ => {
                self.pending
                    .insert(note.key, (note.priority, seq, note.text));
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// Drena las notas ordenadas por prioridad sin exceder `NOTE_BATCH_BUDGET_BYTES`.
    pub fn drain_batch(&mut self) -> String {
        if self.pending.is_empty() {
            return String::new();
        }
        let mut items: Vec<(NotePriority, u64, String)> =
            std::mem::take(&mut self.pending).into_values().collect();
        items.sort_by_key(|(prio, seq, _)| (*prio, *seq));

        let mut out = String::new();
        for (_, _, text) in items {
            let line = if out.is_empty() {
                text
            } else {
                format!("\n{text}")
            };
            if out.len() + line.len() <= NOTE_BATCH_BUDGET_BYTES {
                out.push_str(&line);
            } else {
                let remaining = NOTE_BATCH_BUDGET_BYTES.saturating_sub(out.len());
                if remaining > 16 {
                    let mut cut = remaining.saturating_sub(3);
                    while cut > 0 && !line.is_char_boundary(cut) {
                        cut -= 1;
                    }
                    out.push_str(&line[..cut]);
                    out.push_str("...");
                }
                break;
            }
        }
        out
    }
}
