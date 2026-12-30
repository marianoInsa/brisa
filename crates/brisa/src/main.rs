use brisa::agent_loop;
use brisa::cli::{parse_args, print_help, Command, VERSION};
use brisa_a2a::{validate_delegation_depth, MAX_A2A_DEPTH};
use brisa_core::events::MAX_EVENT_DEPTH;
use brisa_learn::SkillScope;
use brisa_llm::ProviderFamily;
use std::process::ExitCode;
use std::time::Duration;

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
        Ok(Command::A2aServe { listen, socket }) => {
            brisa::autonomous_runtime::run_headless_a2a_server(listen, socket)
        }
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
        Ok(Command::Skill(cmd)) => brisa::learning_runtime::execute_skill_command(cmd),
        Ok(Command::Learn(cmd)) => brisa::learning_runtime::execute_learn_command(cmd),
        Ok(Command::Verify(cmd)) => brisa::learning_runtime::execute_verify_command(cmd),
        Ok(Command::Memory(cmd)) => brisa::learning_runtime::execute_memory_command(cmd),
        Ok(Command::Run(opts)) => {
            let _ = (
                MAX_EVENT_DEPTH,
                validate_delegation_depth(MAX_A2A_DEPTH),
                ProviderFamily::Anthropic,
                SkillScope::Project,
            );
            agent_loop::execute_run(opts)
        }
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use brisa::cli::*;
    use brisa_tui::OutputMode;

    #[test]
    fn parses_known_flags_and_rejects_invalid() {
        assert_eq!(
            parse_args(["brisa".into(), "--version".into()]),
            Ok(Command::Version)
        );
        assert_eq!(
            parse_args(["brisa".into(), "--json".into()]),
            Ok(Command::Run(RunOptions {
                output_mode: OutputMode::Json,
                ..Default::default()
            }))
        );
        assert_eq!(
            parse_args(["brisa".into(), "--idle-probe".into(), "5".into()]),
            Ok(Command::IdleProbe(5))
        );
        assert!(parse_args(["brisa".into(), "--idle-probe".into(), "0".into()]).is_err());
        assert!(parse_args(["brisa".into(), "--unknown".into()]).is_err());
    }
}
