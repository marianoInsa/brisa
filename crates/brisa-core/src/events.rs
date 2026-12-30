//! Tipos base del bus de eventos interno con secuencia monotónica y límite anti-ciclos.

use std::sync::atomic::{AtomicU64, Ordering};

/// Profundidad máxima de encadenamiento de eventos derivados (`ADR-004`).
pub const MAX_EVENT_DEPTH: u8 = 4;

/// Presupuesto máximo por lote de notas enviadas al modelo (`ADR-004`).
pub const NOTE_BATCH_BUDGET_BYTES: usize = 6144;

/// Generador monotónico de secuencias para el bus de eventos.
#[derive(Debug, Default)]
pub struct EventBusSequence {
    next: AtomicU64,
}

impl EventBusSequence {
    pub const fn new() -> Self {
        Self {
            next: AtomicU64::new(1),
        }
    }

    pub fn next_seq(&self) -> u64 {
        self.next.fetch_add(1, Ordering::Relaxed)
    }
}

/// Envoltorio tipado de evento con trazabilidad causal y guarda anti-ciclos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventEnvelope<T> {
    pub seq: u64,
    pub causation_seq: Option<u64>,
    pub depth: u8,
    pub payload: T,
}

impl<T> EventEnvelope<T> {
    pub fn try_new(seq: u64, causation_seq: Option<u64>, depth: u8, payload: T) -> Option<Self> {
        if depth >= MAX_EVENT_DEPTH {
            return None;
        }
        Some(Self {
            seq,
            causation_seq,
            depth,
            payload,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sequence_is_monotonic_and_depth_is_bounded() {
        let bus = EventBusSequence::new();
        assert_eq!(bus.next_seq(), 1);
        assert_eq!(bus.next_seq(), 2);
        assert!(EventEnvelope::try_new(1, None, 0, "ok").is_some());
        assert!(EventEnvelope::try_new(2, Some(1), MAX_EVENT_DEPTH, "loop").is_none());
    }
}
