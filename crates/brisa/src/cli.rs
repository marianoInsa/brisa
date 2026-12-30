//! Parser de argumentos CLI para `brisa` (`RF-023`, `KB-012`, `KB-013`).

use brisa_core::security::ApprovalMode;
use brisa_learn::SkillScope;
use brisa_llm::ProviderFamily;
use brisa_tui::OutputMode;
use std::net::SocketAddr;
use std::path::PathBuf;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunOptions {
    pub output_mode: OutputMode,
    pub prompt: Option<String>,
    pub provider: Option<ProviderFamily>,
    pub model: Option<String>,
    pub base_url: Option<String>,
    pub approval_mode: ApprovalMode,
    pub max_turns: u32,
    pub resume_session: Option<String>,
    pub fork_session: Option<String>,
    pub handoff_target: Option<(ProviderFamily, Option<String>)>,
    pub list_sessions: bool,
    pub tdd_enabled: bool,
    pub tdd_review_red: bool,
    pub start_autonomous: bool,
}

impl Default for RunOptions {
    fn default() -> Self {
        Self {
            output_mode: OutputMode::Tui,
            prompt: None,
            provider: None,
            model: None,
            base_url: None,
            approval_mode: ApprovalMode::Auto,
            max_turns: 12,
            resume_session: None,
            fork_session: None,
            handoff_target: None,
            list_sessions: false,
            tdd_enabled: false,
            tdd_review_red: false,
            start_autonomous: false,
        }
    }
}

/// Subcomandos del gestor de habilidades en terminal (`KB-028`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkillCommand {
    List,
    Show {
        id: String,
    },
    Edit {
        id: String,
        file: PathBuf,
    },
    Enable {
        id: String,
    },
    Disable {
        id: String,
    },
    Remove {
        id: String,
    },
    ResetMetrics,
    Trust {
        approve: bool,
        confirm_token: Option<String>,
    },
    Approve {
        draft_id: String,
        scope: SkillScope,
    },
    Discard {
        draft_id: String,
    },
}

/// Subcomandos de aprendizaje y métricas (`KB-029`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LearnCommand {
    Status,
    Scan,
    Reset,
}

/// Subcomandos de verificación local `verify-*` (`KB-041`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerifyCommand {
    List,
    Maintain {
        id: Option<String>,
    },
    Doctor {
        id: String,
    },
    Pin {
        id: String,
        confirm_token: Option<String>,
    },
}

/// Subcomandos del ciclo de memoria local (`KB-041`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MemoryCommand {
    Status,
    Ruminate,
    Meditate,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Version,
    Help,
    Run(RunOptions),
    IdleProbe(u64),
    A2aServe {
        listen: Option<SocketAddr>,
        socket: Option<PathBuf>,
    },
    InternalTddSandbox {
        ro_dirs: Vec<PathBuf>,
        rw_dirs: Vec<PathBuf>,
        cmd: Vec<String>,
    },
    Skill(SkillCommand),
    Learn(LearnCommand),
    Verify(VerifyCommand),
    Memory(MemoryCommand),
}

pub fn print_help() {
    println!(
        "Brisa {VERSION} — Harness adaptativo para agentes en terminal\n\
         \n\
         USO:\n\
           brisa [OPCIONES]\n\
           brisa a2a serve [--listen 127.0.0.1:<PUERTO> | --socket <RUTA>]\n\
         brisa skill list|show <id>|edit <id> <archivo.md>|enable <id>|disable <id>|remove <id>|reset-metrics|trust [approve [--confirm <token>]]|approve <draft_id> [--scope project|global|repo-private]|discard <draft_id>\n\
         brisa learn status|scan|reset\n\
         brisa verify list|maintain [<id>]|doctor <id>|pin <id> [--confirm <token>]\n\
         brisa memory status|ruminate|meditate\n\
         \n\
         OPCIONES:\n\
           -V, --version                Muestra la version y termina\n\
           -h, --help                   Muestra esta ayuda\n\
               --plain                  Salida en texto plano sin TUI\n\
               --json                   Salida estructurada NDJSON\n\
               --autonomous             Abre directamente la pestana [2:AUTONOMO]\n\
           -p, --prompt <TEXTO>         Ejecuta una peticion one-shot\n\
               --provider <FAMILIA>     anthropic | openai | gemini | openai-compat\n\
               --model <MODELO>         Modelo a utilizar\n\
               --base-url <URL>         Endpoint base del proveedor\n\
               --approval-mode <MODO>   read | ask | auto (default: auto)\n\
               --yolo                   Auto-aprueba todo (muestra banner permanente)\n\
               --max-turns <N>          Maximo de turnos agénticos (default: 12)\n\
               --resume <ID>            Reanuda una sesion local persistida\n\
               --fork <ID>              Bifurca una sesion local existente\n\
               --handoff <PROV[:MOD]>   Traspasa contexto a otro proveedor\n\
               --list-sessions          Lista sesiones guardadas del workspace\n\
               --tdd                    Activa el Motor TDD estricto en Modo Copiloto\n\
               --tdd-review-red         Exige aprobacion humana antes de sellar RED -> GREEN\n\
               --idle-probe <SEGS>      Sonda pasiva de reposo para gates CI (1..=30)"
    );
}

pub fn parse_args<I>(args: I) -> Result<Command, String>
where
    I: IntoIterator<Item = String>,
{
    let mut iter = args.into_iter().skip(1).peekable();
    let mut opts = RunOptions::default();

    if iter.peek().map(String::as_str) == Some("a2a") {
        let _ = iter.next();
        if iter.next().as_deref() != Some("serve") {
            return Err(
                "subcomando A2A válido: brisa a2a serve [--listen <ip:puerto> | --socket <ruta>]"
                    .into(),
            );
        }
        let mut listen: Option<SocketAddr> = None;
        let mut socket: Option<PathBuf> = None;
        while let Some(arg) = iter.next() {
            match arg.as_str() {
                "--listen" => {
                    let raw = next_val(&mut iter, "--listen")?;
                    let addr: SocketAddr = raw
                        .parse()
                        .map_err(|_| format!("dirección --listen inválida: {raw}"))?;
                    if !addr.ip().is_loopback() {
                        return Err(format!(
                            "por seguridad (RNF-015) --listen solo acepta direcciones loopback, recibido: {addr}"
                        ));
                    }
                    listen = Some(addr);
                }
                "--socket" => {
                    let raw = next_val(&mut iter, "--socket")?;
                    if raw.trim().is_empty() {
                        return Err("--socket no puede ser vacío".into());
                    }
                    socket = Some(PathBuf::from(raw));
                }
                other => return Err(format!("opción desconocida en 'a2a serve': {other}")),
            }
        }
        return Ok(Command::A2aServe { listen, socket });
    }

    if iter.peek().map(String::as_str) == Some("skill") {
        let _ = iter.next();
        return parse_skill_subcommand(&mut iter);
    }
    if iter.peek().map(String::as_str) == Some("learn") {
        let _ = iter.next();
        return parse_learn_subcommand(&mut iter);
    }
    if iter.peek().map(String::as_str) == Some("verify") {
        let _ = iter.next();
        return parse_verify_subcommand(&mut iter);
    }
    if iter.peek().map(String::as_str) == Some("memory") {
        let _ = iter.next();
        return parse_memory_subcommand(&mut iter);
    }

    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-V" | "--version" => return Ok(Command::Version),
            "-h" | "--help" => return Ok(Command::Help),
            "--plain" => opts.output_mode = OutputMode::Plain,
            "--json" => opts.output_mode = OutputMode::Json,
            "--autonomous" => opts.start_autonomous = true,
            "--list-sessions" => opts.list_sessions = true,
            "--tdd" => opts.tdd_enabled = true,
            "--tdd-review-red" => {
                opts.tdd_enabled = true;
                opts.tdd_review_red = true;
            }
            "--yolo" => opts.approval_mode = ApprovalMode::Yolo,
            "-p" | "--prompt" => {
                let val = next_val(&mut iter, &arg)?;
                opts.prompt = Some(val);
            }
            "--provider" => {
                let val = next_val(&mut iter, &arg)?;
                opts.provider = Some(parse_provider_family(&val)?);
            }
            "--model" => {
                opts.model = Some(next_val(&mut iter, &arg)?);
            }
            "--base-url" => {
                opts.base_url = Some(next_val(&mut iter, &arg)?);
            }
            "--approval-mode" => {
                let val = next_val(&mut iter, &arg)?;
                opts.approval_mode = match val.as_str() {
                    "read" => ApprovalMode::Read,
                    "ask" => ApprovalMode::Ask,
                    "auto" => ApprovalMode::Auto,
                    other => {
                        return Err(format!(
                            "approval-mode inválido '{other}' (usa read|ask|auto o --yolo)"
                        ))
                    }
                };
            }
            "--max-turns" => {
                let raw = next_val(&mut iter, &arg)?;
                let n: u32 = raw
                    .parse()
                    .map_err(|_| format!("valor inválido para --max-turns: {raw}"))?;
                if n == 0 || n > 100 {
                    return Err("--max-turns debe estar entre 1 y 100".into());
                }
                opts.max_turns = n;
            }
            "--resume" => {
                opts.resume_session = Some(next_val(&mut iter, &arg)?);
            }
            "--fork" => {
                opts.fork_session = Some(next_val(&mut iter, &arg)?);
            }
            "--handoff" => {
                let raw = next_val(&mut iter, &arg)?;
                opts.handoff_target = Some(parse_handoff_target(&raw)?);
            }
            "--idle-probe" => {
                let raw = next_val(&mut iter, &arg)?;
                let secs: u64 = raw
                    .parse()
                    .map_err(|_| format!("valor invalido para --idle-probe: {raw}"))?;
                if !(1..=30).contains(&secs) {
                    return Err("--idle-probe debe estar entre 1 y 30 segundos".to_string());
                }
                return Ok(Command::IdleProbe(secs));
            }
            "--internal-tdd-sandbox" => {
                let mut ro_dirs = Vec::new();
                let mut rw_dirs = Vec::new();
                let mut cmd = Vec::new();
                let mut saw_sep = false;
                while let Some(next) = iter.next() {
                    if saw_sep {
                        cmd.push(next);
                        continue;
                    }
                    match next.as_str() {
                        "--" => saw_sep = true,
                        "--ro" => ro_dirs.push(PathBuf::from(next_val(&mut iter, "--ro")?)),
                        "--rw" => rw_dirs.push(PathBuf::from(next_val(&mut iter, "--rw")?)),
                        other => {
                            return Err(format!(
                                "opción inválida en --internal-tdd-sandbox: {other}"
                            ))
                        }
                    }
                }
                if !saw_sep || cmd.is_empty() {
                    return Err("--internal-tdd-sandbox requiere '-- <comando>'".to_string());
                }
                return Ok(Command::InternalTddSandbox {
                    ro_dirs,
                    rw_dirs,
                    cmd,
                });
            }
            other => return Err(format!("argumento desconocido: {other}")),
        }
    }

    Ok(Command::Run(opts))
}

fn next_val<I: Iterator<Item = String>>(iter: &mut I, flag: &str) -> Result<String, String> {
    iter.next()
        .ok_or_else(|| format!("falta valor para {flag}"))
}

fn ensure_no_extra<I: Iterator<Item = String>>(iter: &mut I, usage: &str) -> Result<(), String> {
    if let Some(extra) = iter.next() {
        return Err(format!("argumento inesperado '{extra}' (uso: {usage})"));
    }
    Ok(())
}

fn parse_skill_subcommand<I: Iterator<Item = String>>(iter: &mut I) -> Result<Command, String> {
    const SKILL_USAGE: &str = "brisa skill <list|show <id>|edit <id> <archivo.md>|enable <id>|disable <id>|remove <id>|reset-metrics|trust [approve [--confirm <token>]]|approve <draft_id> [--scope project|global|repo-private]|discard <draft_id>>";
    let sub = iter
        .next()
        .ok_or_else(|| format!("falta subcomando (uso: {SKILL_USAGE})"))?;
    let cmd = match sub.as_str() {
        "list" => {
            ensure_no_extra(iter, "brisa skill list")?;
            SkillCommand::List
        }
        "show" => {
            let id = next_val(iter, "brisa skill show <id>")?;
            ensure_no_extra(iter, "brisa skill show <id>")?;
            SkillCommand::Show { id }
        }
        "edit" => {
            let id = next_val(iter, "brisa skill edit <id> <archivo.md>")?;
            let file = next_val(iter, "brisa skill edit <id> <archivo.md>")?;
            ensure_no_extra(iter, "brisa skill edit <id> <archivo.md>")?;
            if file.trim().is_empty() {
                return Err("archivo inválido para 'brisa skill edit'".into());
            }
            SkillCommand::Edit {
                id,
                file: PathBuf::from(file),
            }
        }
        "enable" => {
            let id = next_val(iter, "brisa skill enable <id>")?;
            ensure_no_extra(iter, "brisa skill enable <id>")?;
            SkillCommand::Enable { id }
        }
        "disable" => {
            let id = next_val(iter, "brisa skill disable <id>")?;
            ensure_no_extra(iter, "brisa skill disable <id>")?;
            SkillCommand::Disable { id }
        }
        "remove" => {
            let id = next_val(iter, "brisa skill remove <id>")?;
            ensure_no_extra(iter, "brisa skill remove <id>")?;
            SkillCommand::Remove { id }
        }
        "reset-metrics" => {
            ensure_no_extra(iter, "brisa skill reset-metrics")?;
            SkillCommand::ResetMetrics
        }
        "trust" => {
            let act = iter.next();
            match act.as_deref() {
                None => SkillCommand::Trust {
                    approve: false,
                    confirm_token: None,
                },
                Some("approve") => {
                    let confirm_token = match iter.next() {
                        None => None,
                        Some(arg) if arg == "--confirm" || arg == "confirm" => Some(
                            next_val(iter, "brisa skill trust approve --confirm <token>")?,
                        ),
                        Some(token) => Some(token),
                    };
                    ensure_no_extra(iter, "brisa skill trust approve [--confirm <token>]")?;
                    if let Some(token) = &confirm_token {
                        if token.trim().is_empty() {
                            return Err("token de confirmación vacío".into());
                        }
                    }
                    SkillCommand::Trust {
                        approve: true,
                        confirm_token,
                    }
                }
                Some(other) => {
                    return Err(format!(
                        "argumento inválido en 'brisa skill trust': {other} (usa: trust [approve [--confirm <token>]])"
                    ))
                }
            }
        }
        "approve" => {
            let draft_id = next_val(
                iter,
                "brisa skill approve <draft_id> [--scope project|global|repo-private]",
            )?;
            let mut scope = SkillScope::Project;
            let mut scope_set = false;
            while let Some(arg) = iter.next() {
                if arg == "--scope" {
                    let raw = next_val(iter, "--scope")?;
                    scope = crate::learning_runtime::parse_skill_scope(&raw)?;
                    scope_set = true;
                } else if let Some(raw) = arg.strip_prefix("--scope=") {
                    scope = crate::learning_runtime::parse_skill_scope(raw)?;
                    scope_set = true;
                } else if !scope_set && !arg.starts_with('-') {
                    scope = crate::learning_runtime::parse_skill_scope(&arg)?;
                    scope_set = true;
                } else {
                    return Err(format!(
                        "opción desconocida en 'brisa skill approve': {arg}"
                    ));
                }
            }
            SkillCommand::Approve { draft_id, scope }
        }
        "discard" => {
            let draft_id = next_val(iter, "brisa skill discard <draft_id>")?;
            ensure_no_extra(iter, "brisa skill discard <draft_id>")?;
            SkillCommand::Discard { draft_id }
        }
        other => {
            return Err(format!(
                "subcomando de skill desconocido '{other}' (uso: {SKILL_USAGE})"
            ))
        }
    };
    Ok(Command::Skill(cmd))
}

fn parse_learn_subcommand<I: Iterator<Item = String>>(iter: &mut I) -> Result<Command, String> {
    const LEARN_USAGE: &str = "brisa learn <status|scan|reset>";
    let sub = iter
        .next()
        .ok_or_else(|| format!("falta subcomando (uso: {LEARN_USAGE})"))?;
    let cmd = match sub.as_str() {
        "status" => {
            ensure_no_extra(iter, "brisa learn status")?;
            LearnCommand::Status
        }
        "scan" => {
            ensure_no_extra(iter, "brisa learn scan")?;
            LearnCommand::Scan
        }
        "reset" => {
            ensure_no_extra(iter, "brisa learn reset")?;
            LearnCommand::Reset
        }
        other => {
            return Err(format!(
                "subcomando de learn desconocido '{other}' (uso: {LEARN_USAGE})"
            ))
        }
    };
    Ok(Command::Learn(cmd))
}

fn parse_verify_subcommand<I: Iterator<Item = String>>(iter: &mut I) -> Result<Command, String> {
    const VERIFY_USAGE: &str = "brisa verify <list|maintain [<id>]|doctor <id>|pin <id>>";
    let sub = iter
        .next()
        .ok_or_else(|| format!("falta subcomando (uso: {VERIFY_USAGE})"))?;
    let cmd = match sub.as_str() {
        "list" => {
            ensure_no_extra(iter, "brisa verify list")?;
            VerifyCommand::List
        }
        "maintain" => {
            let id = iter.next();
            ensure_no_extra(iter, "brisa verify maintain [<id>]")?;
            VerifyCommand::Maintain { id }
        }
        "doctor" => {
            let id = next_val(iter, "brisa verify doctor <id>")?;
            ensure_no_extra(iter, "brisa verify doctor <id>")?;
            VerifyCommand::Doctor { id }
        }
        "pin" => {
            let id = next_val(iter, "brisa verify pin <id> [--confirm <token>]")?;
            let confirm_token = match iter.next() {
                None => None,
                Some(arg) if arg == "--confirm" || arg == "confirm" => {
                    Some(next_val(iter, "brisa verify pin <id> --confirm <token>")?)
                }
                Some(other) => {
                    return Err(format!(
                        "argumento inválido en 'brisa verify pin': {other} (usa: --confirm <token>)"
                    ))
                }
            };
            ensure_no_extra(iter, "brisa verify pin <id> [--confirm <token>]")?;
            if let Some(token) = &confirm_token {
                if token.trim().is_empty() {
                    return Err("token de confirmación vacío".into());
                }
            }
            VerifyCommand::Pin { id, confirm_token }
        }
        other => {
            return Err(format!(
                "subcomando de verify desconocido '{other}' (uso: {VERIFY_USAGE})"
            ))
        }
    };
    Ok(Command::Verify(cmd))
}

fn parse_memory_subcommand<I: Iterator<Item = String>>(iter: &mut I) -> Result<Command, String> {
    const MEMORY_USAGE: &str = "brisa memory <status|ruminate|meditate>";
    let sub = iter
        .next()
        .ok_or_else(|| format!("falta subcomando (uso: {MEMORY_USAGE})"))?;
    let cmd = match sub.as_str() {
        "status" => {
            ensure_no_extra(iter, "brisa memory status")?;
            MemoryCommand::Status
        }
        "ruminate" => {
            ensure_no_extra(iter, "brisa memory ruminate")?;
            MemoryCommand::Ruminate
        }
        "meditate" => {
            ensure_no_extra(iter, "brisa memory meditate")?;
            MemoryCommand::Meditate
        }
        other => {
            return Err(format!(
                "subcomando de memory desconocido '{other}' (uso: {MEMORY_USAGE})"
            ))
        }
    };
    Ok(Command::Memory(cmd))
}

pub fn parse_provider_family(raw: &str) -> Result<ProviderFamily, String> {
    match raw.to_ascii_lowercase().as_str() {
        "anthropic" => Ok(ProviderFamily::Anthropic),
        "openai" => Ok(ProviderFamily::OpenAi),
        "gemini" => Ok(ProviderFamily::Gemini),
        "openai-compat" | "openai_compatible" | "compat" => Ok(ProviderFamily::OpenAiCompatible),
        other => Err(format!(
            "proveedor desconocido '{other}' (usa anthropic|openai|gemini|openai-compat)"
        )),
    }
}

fn parse_handoff_target(raw: &str) -> Result<(ProviderFamily, Option<String>), String> {
    if let Some((prov, model)) = raw.split_once(':') {
        let fam = parse_provider_family(prov)?;
        let m = if model.trim().is_empty() {
            None
        } else {
            Some(model.trim().to_string())
        };
        Ok((fam, m))
    } else {
        Ok((parse_provider_family(raw)?, None))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Command, String> {
        parse_args(args.iter().map(|s| (*s).to_string()))
    }

    #[test]
    fn parses_skill_subcommands_and_scopes() {
        assert_eq!(
            parse(&["brisa", "skill", "list"]),
            Ok(Command::Skill(SkillCommand::List))
        );
        assert_eq!(
            parse(&["brisa", "skill", "show", "rust-errors"]),
            Ok(Command::Skill(SkillCommand::Show {
                id: "rust-errors".into()
            }))
        );
        assert_eq!(
            parse(&["brisa", "skill", "edit", "rust-errors", "nuevo.md"]),
            Ok(Command::Skill(SkillCommand::Edit {
                id: "rust-errors".into(),
                file: PathBuf::from("nuevo.md"),
            }))
        );
        assert_eq!(
            parse(&["brisa", "skill", "enable", "rust-errors"]),
            Ok(Command::Skill(SkillCommand::Enable {
                id: "rust-errors".into()
            }))
        );
        assert_eq!(
            parse(&["brisa", "skill", "disable", "rust-errors"]),
            Ok(Command::Skill(SkillCommand::Disable {
                id: "rust-errors".into()
            }))
        );
        assert_eq!(
            parse(&["brisa", "skill", "remove", "rust-errors"]),
            Ok(Command::Skill(SkillCommand::Remove {
                id: "rust-errors".into()
            }))
        );
        assert_eq!(
            parse(&["brisa", "skill", "reset-metrics"]),
            Ok(Command::Skill(SkillCommand::ResetMetrics))
        );
        assert_eq!(
            parse(&["brisa", "skill", "trust"]),
            Ok(Command::Skill(SkillCommand::Trust {
                approve: false,
                confirm_token: None,
            }))
        );
        assert_eq!(
            parse(&["brisa", "skill", "trust", "approve"]),
            Ok(Command::Skill(SkillCommand::Trust {
                approve: true,
                confirm_token: None,
            }))
        );
        assert_eq!(
            parse(&["brisa", "skill", "trust", "approve", "--confirm", "tok123"]),
            Ok(Command::Skill(SkillCommand::Trust {
                approve: true,
                confirm_token: Some("tok123".into()),
            }))
        );
        assert_eq!(
            parse(&["brisa", "skill", "trust", "approve", "confirm", "tok456"]),
            Ok(Command::Skill(SkillCommand::Trust {
                approve: true,
                confirm_token: Some("tok456".into()),
            }))
        );
        assert!(parse(&["brisa", "skill", "trust", "approve", "--confirm"]).is_err());
        assert_eq!(
            parse(&["brisa", "skill", "approve", "skill-abc"]),
            Ok(Command::Skill(SkillCommand::Approve {
                draft_id: "skill-abc".into(),
                scope: SkillScope::Project,
            }))
        );
        assert_eq!(
            parse(&[
                "brisa",
                "skill",
                "approve",
                "skill-abc",
                "--scope",
                "repo-private"
            ]),
            Ok(Command::Skill(SkillCommand::Approve {
                draft_id: "skill-abc".into(),
                scope: SkillScope::RepoPrivate,
            }))
        );
        assert_eq!(
            parse(&["brisa", "skill", "approve", "skill-abc", "global"]),
            Ok(Command::Skill(SkillCommand::Approve {
                draft_id: "skill-abc".into(),
                scope: SkillScope::Global,
            }))
        );
        assert_eq!(
            parse(&["brisa", "skill", "discard", "skill-abc"]),
            Ok(Command::Skill(SkillCommand::Discard {
                draft_id: "skill-abc".into()
            }))
        );
    }

    #[test]
    fn parses_learn_subcommands_and_rejects_invalid() {
        assert_eq!(
            parse(&["brisa", "learn", "status"]),
            Ok(Command::Learn(LearnCommand::Status))
        );
        assert_eq!(
            parse(&["brisa", "learn", "scan"]),
            Ok(Command::Learn(LearnCommand::Scan))
        );
        assert_eq!(
            parse(&["brisa", "learn", "reset"]),
            Ok(Command::Learn(LearnCommand::Reset))
        );
        assert!(parse(&["brisa", "skill"]).is_err());
        assert!(parse(&["brisa", "skill", "nope"]).is_err());
        assert!(parse(&["brisa", "skill", "show"]).is_err());
        assert!(parse(&["brisa", "skill", "approve", "id", "--scope", "x"]).is_err());
        assert!(parse(&["brisa", "learn"]).is_err());
        assert!(parse(&["brisa", "learn", "other"]).is_err());
    }

    #[test]
    fn parses_verify_and_memory_subcommands() {
        assert_eq!(
            parse(&["brisa", "verify", "list"]),
            Ok(Command::Verify(VerifyCommand::List))
        );
        assert_eq!(
            parse(&["brisa", "verify", "maintain"]),
            Ok(Command::Verify(VerifyCommand::Maintain { id: None }))
        );
        assert_eq!(
            parse(&["brisa", "verify", "maintain", "verify-web"]),
            Ok(Command::Verify(VerifyCommand::Maintain {
                id: Some("verify-web".into())
            }))
        );
        assert_eq!(
            parse(&["brisa", "verify", "doctor", "verify-web"]),
            Ok(Command::Verify(VerifyCommand::Doctor {
                id: "verify-web".into()
            }))
        );
        assert_eq!(
            parse(&["brisa", "verify", "pin", "verify-web"]),
            Ok(Command::Verify(VerifyCommand::Pin {
                id: "verify-web".into(),
                confirm_token: None,
            }))
        );
        assert_eq!(
            parse(&[
                "brisa",
                "verify",
                "pin",
                "verify-web",
                "--confirm",
                "tok123"
            ]),
            Ok(Command::Verify(VerifyCommand::Pin {
                id: "verify-web".into(),
                confirm_token: Some("tok123".into()),
            }))
        );
        assert!(parse(&["brisa", "verify", "pin", "verify-web", "--confirm"]).is_err());
        assert_eq!(
            parse(&["brisa", "memory", "status"]),
            Ok(Command::Memory(MemoryCommand::Status))
        );
        assert_eq!(
            parse(&["brisa", "memory", "ruminate"]),
            Ok(Command::Memory(MemoryCommand::Ruminate))
        );
        assert_eq!(
            parse(&["brisa", "memory", "meditate"]),
            Ok(Command::Memory(MemoryCommand::Meditate))
        );
        assert!(parse(&["brisa", "verify"]).is_err());
        assert!(parse(&["brisa", "verify", "nope"]).is_err());
        assert!(parse(&["brisa", "verify", "doctor"]).is_err());
        assert!(parse(&["brisa", "verify", "list", "extra"]).is_err());
        assert!(parse(&["brisa", "memory"]).is_err());
        assert!(parse(&["brisa", "memory", "nope"]).is_err());
        assert!(parse(&["brisa", "memory", "status", "extra"]).is_err());
    }
}
