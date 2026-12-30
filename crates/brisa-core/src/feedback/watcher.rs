//! *Change Observer* sobre `notify` con supresión de eco propio y fallback `DegradedLstat` (`OPT-010`).

use crate::context::ReadLedger;
use crate::events::{EventBusSequence, EventEnvelope};
use crate::security::is_sensitive_path;
use crate::tdd::glob::{normalize_rel_path, GitignoreFilter};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeObserverMode {
    NativeWatcher,
    DegradedLstat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FsChangeKind {
    Modified,
    Created,
    Removed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FsChangeEvent {
    pub rel_path: String,
    pub kind: FsChangeKind,
}

/// Registra escrituras propias recientes para suprimir ecos del watcher (`ADR-004`).
#[derive(Debug, Default, Clone)]
pub struct WriteEchoLedger {
    inner: Arc<Mutex<BTreeMap<String, Instant>>>,
}

impl WriteEchoLedger {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record_own_write(&self, rel_path: &Path) {
        let key = normalize_rel_path(rel_path);
        if let Ok(mut guard) = self.inner.lock() {
            guard.insert(key, Instant::now());
        }
    }

    pub fn is_own_echo(&self, rel_path: &str, window: Duration) -> bool {
        let Ok(mut guard) = self.inner.lock() else {
            return false;
        };
        let now = Instant::now();
        guard.retain(|_, ts| now.duration_since(*ts) <= window);
        guard.contains_key(rel_path)
    }
}

/// Observador de cambios en el workspace dirigido por eventos (`0%` CPU en reposo).
pub struct ChangeObserver {
    mode: ChangeObserverMode,
    _watcher: Option<RecommendedWatcher>,
    rx: mpsc::Receiver<EventEnvelope<FsChangeEvent>>,
    workspace_root: PathBuf,
    echo: WriteEchoLedger,
    bus_seq: Arc<EventBusSequence>,
}

impl ChangeObserver {
    pub fn start(
        workspace_root: PathBuf,
        brisa_data_dir: Option<PathBuf>,
        echo: WriteEchoLedger,
    ) -> Self {
        let (tx, rx) = mpsc::channel(256);
        let bus_seq = Arc::new(EventBusSequence::new());

        let gi_content = fs::read_to_string(workspace_root.join(".gitignore")).unwrap_or_default();
        let filter = GitignoreFilter::from_gitignore_str(&gi_content, Vec::new());
        let canon_root =
            fs::canonicalize(&workspace_root).unwrap_or_else(|_| workspace_root.clone());
        let canon_for_cb = canon_root.clone();
        let echo_c = echo.clone();
        let seq_c = Arc::clone(&bus_seq);

        let watcher_res = notify::recommended_watcher(move |res: notify::Result<Event>| {
            let Ok(ev) = res else {
                return;
            };
            let kind = match ev.kind {
                EventKind::Create(_) => FsChangeKind::Created,
                EventKind::Modify(_) => FsChangeKind::Modified,
                EventKind::Remove(_) => FsChangeKind::Removed,
                _ => return,
            };
            for abs_path in ev.paths {
                let rel = abs_path
                    .strip_prefix(&canon_for_cb)
                    .or_else(|_| abs_path.strip_prefix(&workspace_root))
                    .unwrap_or(&abs_path);
                let norm = normalize_rel_path(rel);
                if norm.is_empty()
                    || norm == ".git"
                    || norm.starts_with(".git/")
                    || filter.is_ignored(Path::new(&norm), false)
                    || is_sensitive_path(Path::new(&norm), brisa_data_dir.as_deref())
                {
                    continue;
                }
                if echo_c.is_own_echo(&norm, Duration::from_millis(500)) {
                    continue;
                }
                if let Some(env) = EventEnvelope::try_new(
                    seq_c.next_seq(),
                    None,
                    0,
                    FsChangeEvent {
                        rel_path: norm,
                        kind,
                    },
                ) {
                    let _ = tx.try_send(env);
                }
            }
        });

        if let Ok(mut w) = watcher_res {
            if w.watch(&canon_root, RecursiveMode::Recursive).is_ok() {
                return Self {
                    mode: ChangeObserverMode::NativeWatcher,
                    _watcher: Some(w),
                    rx,
                    workspace_root: canon_root,
                    echo,
                    bus_seq,
                };
            }
        }

        Self {
            mode: ChangeObserverMode::DegradedLstat,
            _watcher: None,
            rx,
            workspace_root: canon_root,
            echo,
            bus_seq,
        }
    }

    pub const fn mode(&self) -> ChangeObserverMode {
        self.mode
    }

    /// Drena eventos disponibles aplicando *debounce* de deduplicación por ruta.
    pub fn drain_debounced(&mut self) -> Vec<EventEnvelope<FsChangeEvent>> {
        let mut by_path: BTreeMap<String, EventEnvelope<FsChangeEvent>> = BTreeMap::new();
        while let Ok(env) = self.rx.try_recv() {
            if self
                .echo
                .is_own_echo(&env.payload.rel_path, Duration::from_millis(500))
            {
                continue;
            }
            by_path.insert(env.payload.rel_path.clone(), env);
        }
        by_path.into_values().collect()
    }

    /// Fallback explícito `DegradedLstat` bajo demanda sobre el *Read Ledger*.
    pub fn poll_degraded_lstat(&self, ledger: &ReadLedger) -> Vec<EventEnvelope<FsChangeEvent>> {
        let mut out = Vec::new();
        for p in ledger.detect_stale_files(&self.workspace_root) {
            let norm = normalize_rel_path(&p);
            if self.echo.is_own_echo(&norm, Duration::from_millis(500)) {
                continue;
            }
            if let Some(env) = EventEnvelope::try_new(
                self.bus_seq.next_seq(),
                None,
                0,
                FsChangeEvent {
                    rel_path: norm,
                    kind: FsChangeKind::Modified,
                },
            ) {
                out.push(env);
            }
        }
        out
    }
}
