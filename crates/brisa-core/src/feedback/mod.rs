//! Feedback determinista: bus de eventos, *Change Observer* y chequeos *parse-only* (`KB-018`).

pub mod batcher;
pub mod parse_only;
pub mod watcher;

pub use batcher::{FeedbackNote, NoteBatcher, NotePriority};
pub use parse_only::{
    ParseCheckBudget, ParseCheckOutcome, ParseOnlyValidator, ParseStateCache, ParseTransitionNote,
};
pub use watcher::{
    ChangeObserver, ChangeObserverMode, FsChangeEvent, FsChangeKind, WriteEchoLedger,
};
