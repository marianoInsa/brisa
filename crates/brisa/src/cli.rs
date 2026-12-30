//! Parser de argumentos CLI para `brisa` (`RF-023`, `KB-012`, `KB-013`).

use brisa_core::security::ApprovalMode;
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
}

pub fn print_help() {
    println!(
        "Brisa {VERSION} — Harness adaptativo para agentes en terminal\n\
         \n\
         USO:\n\
           brisa [OPCIONES]\n\
           brisa a2a serve [--listen 127.0.0.1:<PUERTO> | --socket <RUTA>]\n\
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
