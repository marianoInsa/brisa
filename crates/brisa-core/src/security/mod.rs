//! Motor de seguridad base: perfiles de aprobación, aislamiento, redacción y hooks (`KB-014`, `ADR-007`).

pub mod anti_injection;
pub mod env;
pub mod redactor;
pub mod sensitive;
pub mod shell_ast;

pub use anti_injection::{sanitize_untrusted_text, wrap_untrusted, SessionNonce};
pub use env::SubprocessEnv;
pub use redactor::{hmac_sha256, Redactor};
pub use sensitive::is_sensitive_path;
pub use shell_ast::{analyze_shell_command, ShellAnalysis, ShellRiskReason};

use crate::platform::resolve_within_workspace;
use crate::tdd::glob::{glob_match, normalize_rel_path};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Perfil de aprobación de herramientas (`DP-007`, `RNF-007`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalMode {
    Read,
    Ask,
    #[default]
    Auto,
    Yolo,
}

impl ApprovalMode {
    /// Banner permanente obligatorio cuando el modo `--yolo` está activo (`ADR-007`).
    pub const fn banner(self) -> Option<&'static str> {
        match self {
            Self::Yolo => Some("[YOLO ACTIVO] Auto-aprobacion sin confirmacion humana"),
            Self::Read | Self::Ask | Self::Auto => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RiskLevel {
    Low,
    Medium,
    High,
    Critical,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActionDecision {
    Allow,
    RequireConfirmation {
        risk: RiskLevel,
        reason: String,
        impact: String,
    },
    Deny {
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolAction<'a> {
    ReadFile {
        path: &'a Path,
    },
    WriteFile {
        path: &'a Path,
        new_content: &'a str,
    },
    EditFile {
        path: &'a Path,
        old_content: Option<&'a str>,
        new_content: &'a str,
    },
    ShellCommand {
        command: &'a str,
    },
    ProcessStart {
        command: &'a str,
    },
    ProcessControl {
        action: &'a str,
    },
}

/// Hook extensible para bloqueo pre-`DEV` HDD (`ADR-009`) y Motor TDD (`ADR-011`).
pub trait WriteGatePolicy: Send + Sync {
    fn evaluate_write(
        &self,
        workspace_root: &Path,
        rel_path: &Path,
        old_content: Option<&str>,
        new_content: &str,
    ) -> Result<(), String>;

    fn evaluate_shell(&self, command: &str) -> Result<(), String>;
}

/// Hook extensible para desvío obligatorio de Zonas Protegidas (`ADR-010`).
pub trait ProtectedZonesPolicy: Send + Sync {
    fn is_protected(&self, rel_path: &Path) -> Option<&'static str>;
}

/// Zonas protegidas por defecto en la Fábrica Autónoma y Copiloto (`ADR-010`).
#[derive(Debug, Clone, Default)]
pub struct DefaultProtectedZones;

const PROTECTED_PATTERNS: &[(&str, &str)] = &[
    ("auth/**", "auth/**"),
    ("**/auth/**", "auth/**"),
    ("payments/**", "payments/**"),
    ("**/payments/**", "payments/**"),
    ("billing/**", "billing/**"),
    ("**/billing/**", "billing/**"),
    ("migrations/**", "migrations/**"),
    ("**/migrations/**", "migrations/**"),
    ("security/**", "security/**"),
    ("**/security/**", "security/**"),
    (".github/workflows/**", ".github/workflows/**"),
    (".agents/skills/**", ".agents/skills/**"),
];

impl ProtectedZonesPolicy for DefaultProtectedZones {
    fn is_protected(&self, rel_path: &Path) -> Option<&'static str> {
        let norm = normalize_rel_path(rel_path).to_ascii_lowercase();
        for (pat, label) in PROTECTED_PATTERNS {
            if glob_match(pat, &norm) {
                return Some(label);
            }
        }
        None
    }
}

/// Motor central de evaluación determinista de seguridad (`KB-014`).
#[derive(Clone)]
pub struct SecurityEngine {
    pub mode: ApprovalMode,
    pub workspace_root: PathBuf,
    pub brisa_data_dir: Option<PathBuf>,
    write_gates: Vec<Arc<dyn WriteGatePolicy>>,
    protected_zones: Arc<dyn ProtectedZonesPolicy>,
}

impl SecurityEngine {
    pub fn new(
        mode: ApprovalMode,
        workspace_root: PathBuf,
        brisa_data_dir: Option<PathBuf>,
    ) -> Self {
        Self {
            mode,
            workspace_root,
            brisa_data_dir,
            write_gates: Vec::new(),
            protected_zones: Arc::new(DefaultProtectedZones),
        }
    }

    pub fn add_write_gate(&mut self, gate: Arc<dyn WriteGatePolicy>) {
        self.write_gates.push(gate);
    }

    pub fn with_protected_zones(mut self, zones: Arc<dyn ProtectedZonesPolicy>) -> Self {
        self.protected_zones = zones;
        self
    }

    pub fn evaluate(&self, action: &ToolAction<'_>) -> ActionDecision {
        match action {
            ToolAction::ReadFile { path } => self.eval_read(path),
            ToolAction::WriteFile { path, new_content } => self.eval_write(path, None, new_content),
            ToolAction::EditFile {
                path,
                old_content,
                new_content,
            } => self.eval_write(path, *old_content, new_content),
            ToolAction::ShellCommand { command } | ToolAction::ProcessStart { command } => {
                self.eval_shell(command)
            }
            ToolAction::ProcessControl { action } => {
                if matches!(*action, "status" | "logs") {
                    ActionDecision::Allow
                } else if self.mode == ApprovalMode::Read {
                    ActionDecision::Deny {
                        reason: "modo read no permite detener procesos".into(),
                    }
                } else if self.mode == ApprovalMode::Ask {
                    ActionDecision::RequireConfirmation {
                        risk: RiskLevel::Medium,
                        reason: format!("control de proceso '{action}' en modo ask"),
                        impact: "afecta proceso en segundo plano".into(),
                    }
                } else {
                    ActionDecision::Allow
                }
            }
        }
    }

    fn eval_read(&self, path: &Path) -> ActionDecision {
        let within = resolve_within_workspace(&self.workspace_root, path, false);
        if is_sensitive_path(path, self.brisa_data_dir.as_deref()) || within.is_err() {
            if self.mode == ApprovalMode::Yolo {
                return ActionDecision::Allow;
            }
            return ActionDecision::RequireConfirmation {
                risk: RiskLevel::High,
                reason: "lectura de ruta sensible o fuera del workspace".into(),
                impact: path.display().to_string(),
            };
        }
        ActionDecision::Allow
    }

    fn eval_write(
        &self,
        path: &Path,
        old_content: Option<&str>,
        new_content: &str,
    ) -> ActionDecision {
        if self.mode == ApprovalMode::Read {
            return ActionDecision::Deny {
                reason: "modo read prohíbe escrituras en disco".into(),
            };
        }

        let resolved = resolve_within_workspace(&self.workspace_root, path, true);
        let rel = self.to_relative(path, resolved.as_deref().ok());

        if let Some(rel_path) = rel.as_deref() {
            for gate in &self.write_gates {
                if let Err(reason) =
                    gate.evaluate_write(&self.workspace_root, rel_path, old_content, new_content)
                {
                    return ActionDecision::Deny { reason };
                }
            }
        }

        if is_sensitive_path(path, self.brisa_data_dir.as_deref()) || resolved.is_err() {
            if self.mode == ApprovalMode::Yolo {
                return ActionDecision::Allow;
            }
            return ActionDecision::RequireConfirmation {
                risk: RiskLevel::Critical,
                reason: "escritura en ruta sensible o fuera del workspace".into(),
                impact: path.display().to_string(),
            };
        }

        if let Some(rel_path) = rel.as_deref() {
            if let Some(zone) = self.protected_zones.is_protected(rel_path) {
                if self.mode != ApprovalMode::Yolo {
                    return ActionDecision::RequireConfirmation {
                        risk: RiskLevel::High,
                        reason: format!("zona protegida ({zone})"),
                        impact: rel_path.display().to_string(),
                    };
                }
            }
        }

        match self.mode {
            ApprovalMode::Ask => ActionDecision::RequireConfirmation {
                risk: RiskLevel::Medium,
                reason: "perfil ask exige confirmación para mutaciones".into(),
                impact: path.display().to_string(),
            },
            ApprovalMode::Auto | ApprovalMode::Yolo => ActionDecision::Allow,
            ApprovalMode::Read => unreachable!(),
        }
    }

    fn eval_shell(&self, command: &str) -> ActionDecision {
        if self.mode == ApprovalMode::Read {
            return ActionDecision::Deny {
                reason: "modo read prohíbe ejecución de comandos shell".into(),
            };
        }

        for gate in &self.write_gates {
            if let Err(reason) = gate.evaluate_shell(command) {
                return ActionDecision::Deny { reason };
            }
        }

        if self.mode != ApprovalMode::Yolo {
            for candidate in shell_ast::extract_shell_path_candidates(command) {
                let p = Path::new(&candidate);
                if let Some(zone) = self.protected_zones.is_protected(p) {
                    return ActionDecision::RequireConfirmation {
                        risk: RiskLevel::High,
                        reason: format!("comando shell toca zona protegida ({zone})"),
                        impact: command.to_string(),
                    };
                }
            }
        }

        let analysis = analyze_shell_command(command, self.brisa_data_dir.as_deref());
        if !analysis.is_safe_in_auto() {
            if self.mode == ApprovalMode::Yolo {
                return ActionDecision::Allow;
            }
            let risk = if analysis.reasons.iter().any(|r| {
                matches!(
                    r,
                    ShellRiskReason::DestructiveCommand | ShellRiskReason::PipeToInterpreter
                )
            }) {
                RiskLevel::Critical
            } else {
                RiskLevel::High
            };
            return ActionDecision::RequireConfirmation {
                risk,
                reason: analysis.detail,
                impact: command.to_string(),
            };
        }

        match self.mode {
            ApprovalMode::Ask => ActionDecision::RequireConfirmation {
                risk: RiskLevel::Medium,
                reason: "perfil ask exige confirmación para ejecutar shell".into(),
                impact: command.to_string(),
            },
            ApprovalMode::Auto | ApprovalMode::Yolo => ActionDecision::Allow,
            ApprovalMode::Read => unreachable!(),
        }
    }

    fn to_relative(&self, raw: &Path, resolved: Option<&Path>) -> Option<PathBuf> {
        if let Some(abs) = resolved {
            if let Ok(canon_root) = std::fs::canonicalize(&self.workspace_root) {
                if let Ok(rel) = abs.strip_prefix(&canon_root) {
                    return Some(rel.to_path_buf());
                }
            }
        }
        if !raw.is_absolute() {
            Some(raw.to_path_buf())
        } else {
            raw.strip_prefix(&self.workspace_root)
                .ok()
                .map(Path::to_path_buf)
        }
    }
}
