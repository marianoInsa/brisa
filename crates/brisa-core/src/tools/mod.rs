//! Núcleo mínimo de herramientas y concurrencia paralela determinista (`KB-012`, `OPT-006`, `OPT-012`).

pub mod exec_tools;
pub mod executor;
pub mod fs_tools;
pub mod schema;

pub use executor::{ToolExecutionResult, ToolExecutor, ToolInvocation};
pub use schema::{core_tool_specs, CoreToolSpec};

use crate::progress::SharedProgressTracker;
use crate::security::{Redactor, SecurityEngine};

/// Contexto compartido para la ejecución segura de herramientas en un workspace.
#[derive(Clone)]
pub struct ToolContext {
    pub security: SecurityEngine,
    pub redactor: Redactor,
    pub progress: Option<SharedProgressTracker>,
}

impl ToolContext {
    pub fn new(security: SecurityEngine, redactor: Redactor) -> Self {
        Self {
            security,
            redactor,
            progress: None,
        }
    }

    pub fn with_progress(mut self, progress: SharedProgressTracker) -> Self {
        self.progress = Some(progress);
        self
    }
}
