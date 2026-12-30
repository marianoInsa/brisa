use brisa_a2a::{validate_delegation_depth, MAX_A2A_DEPTH};
use brisa_core::events::MAX_EVENT_DEPTH;
use brisa_learn::SkillScope;
use brisa_llm::ProviderFamily;
use brisa_tui::OutputMode;
use std::process::ExitCode;
use std::time::Duration;

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn print_help() {
    println!(
        "Brisa {VERSION} — Harness adaptativo para agentes en terminal\n\
         \n\
         USO:\n\
           brisa [OPCIONES]\n\
         \n\
         OPCIONES:\n\
           -V, --version            Muestra la version y termina\n\
           -h, --help               Muestra esta ayuda\n\
               --plain              Salida en texto plano sin TUI\n\
               --json               Salida estructurada NDJSON\n\
               --idle-probe <SEGS>  Sonda pasiva de reposo para gates CI (1..=30)"
    );
}

#[derive(Debug, PartialEq, Eq)]
enum Command {
    Version,
    Help,
    Run(OutputMode),
    IdleProbe(u64),
    InternalTddSandbox {
        ro_dirs: Vec<std::path::PathBuf>,
        rw_dirs: Vec<std::path::PathBuf>,
        cmd: Vec<String>,
    },
}

fn parse_args<I>(args: I) -> Result<Command, String>
where
    I: IntoIterator<Item = String>,
{
    let mut iter = args.into_iter().skip(1);
    let mut mode = OutputMode::Tui;

    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-V" | "--version" => return Ok(Command::Version),
            "-h" | "--help" => return Ok(Command::Help),
            "--plain" => mode = OutputMode::Plain,
            "--json" => mode = OutputMode::Json,
            "--idle-probe" => {
                let raw = iter
                    .next()
                    .ok_or_else(|| "falta valor para --idle-probe".to_string())?;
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
                        "--ro" => {
                            let d = iter
                                .next()
                                .ok_or_else(|| "falta ruta después de --ro".to_string())?;
                            ro_dirs.push(std::path::PathBuf::from(d));
                        }
                        "--rw" => {
                            let d = iter
                                .next()
                                .ok_or_else(|| "falta ruta después de --rw".to_string())?;
                            rw_dirs.push(std::path::PathBuf::from(d));
                        }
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

    Ok(Command::Run(mode))
}

fn run_idle_probe(secs: u64) -> ExitCode {
    let Ok(rt) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        eprintln!("no se pudo inicializar runtime async");
        return ExitCode::FAILURE;
    };

    rt.block_on(async move {
        let _ = tokio::net::TcpListener::bind("127.0.0.1:0").await;
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(secs)) => {}
            _ = tokio::signal::ctrl_c() => {}
        }
    });
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    match parse_args(std::env::args()) {
        Ok(Command::Version) => {
            println!("brisa {VERSION}");
            ExitCode::SUCCESS
        }
        Ok(Command::Help) => {
            print_help();
            ExitCode::SUCCESS
        }
        Ok(Command::IdleProbe(secs)) => run_idle_probe(secs),
        Ok(Command::InternalTddSandbox {
            ro_dirs,
            rw_dirs,
            cmd,
        }) => match brisa_core::tdd::sandbox::exec_with_landlock(&ro_dirs, &rw_dirs, &cmd) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("error: {err}");
                ExitCode::FAILURE
            }
        },
        Ok(Command::Run(mode)) => {
            // Referencia explícita a contratos base mientras avanza la fase de fundaciones.
            let _ = (
                MAX_EVENT_DEPTH,
                validate_delegation_depth(MAX_A2A_DEPTH),
                ProviderFamily::Anthropic,
                SkillScope::Project,
            );
            match mode {
                OutputMode::Json => {
                    println!(
                        "{}",
                        serde_json::json!({
                            "schema_version": 1,
                            "status": "bootstrap",
                            "version": VERSION
                        })
                    );
                }
                OutputMode::Plain | OutputMode::Tui => {
                    println!("brisa {VERSION}: nucleo inicializado (modo bootstrap)");
                }
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_known_flags_and_rejects_invalid() {
        assert_eq!(
            parse_args(["brisa".into(), "--version".into()]),
            Ok(Command::Version)
        );
        assert_eq!(
            parse_args(["brisa".into(), "--json".into()]),
            Ok(Command::Run(OutputMode::Json))
        );
        assert_eq!(
            parse_args(["brisa".into(), "--idle-probe".into(), "5".into()]),
            Ok(Command::IdleProbe(5))
        );
        assert!(parse_args(["brisa".into(), "--idle-probe".into(), "0".into()]).is_err());
        assert!(parse_args(["brisa".into(), "--unknown".into()]).is_err());
    }
}
