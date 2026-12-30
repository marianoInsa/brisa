//! Optimizador de contexto: *Read Ledger*, *outlines*, búsqueda nativa y *folding* (`KB-017`, `OPT-007..009`).

pub mod folding;
pub mod outline;
pub mod read_ledger;
pub mod search;

pub use folding::{build_log_preview, estimate_tokens, fold_aged_tool_output, should_compact};
pub use outline::{extract_outline, OutlineItem};
pub use read_ledger::{FileFingerprint, ReadLedger, ReadOutcome, StaleWriteError};
pub use search::{search_workspace, SearchHit, SearchQuery};
