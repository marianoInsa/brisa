//! Bucle agéntico `--plain` / `--json` *one-shot* conectado a `brisa-llm`, herramientas y sesiones (`KB-012`, `KB-013`).

use crate::cli::{RunOptions, VERSION};
use crate::copilot_runtime::{CopilotConfig, CopilotController};
use brisa_core::platform::{data_dir, verify_private_permissions};
use brisa_core::security::{Redactor, SecurityEngine, SessionNonce};
use brisa_core::session::{now_unix_ms, SessionEvent, SessionManager, UsageLog, UsageRecord};
use brisa_core::tools::{core_tool_specs, ToolContext, ToolExecutor, ToolInvocation};
use brisa_llm::{
    build_handoff_package, AnthropicProvider, ApiKey, CacheCatalog, CanonicalMessage,
    CanonicalRequest, CompatProfile, ContentBlock, GeminiProvider, HttpPool, LlmProvider,
    OpenAiCompatibleProvider, OpenAiProvider, ProviderConfig, ProviderFamily, Role, StopReason,
    StreamEvent, TokenUsage, ToolSpec,
};
use brisa_tui::{run_reactive_loop, AppState, CoreEvent, OutputMode, TerminalGuard, UiAction};
use ratatui::{backend::CrosstermBackend, Terminal};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{IsTerminal, Read};
use std::process::ExitCode;
use std::time::Instant;
use tokio::sync::mpsc;

pub fn execute_run(opts: RunOptions) -> ExitCode {
    if let Some(banner) = opts.approval_mode.banner() {
        eprintln!("{banner}");
    }

    let Ok(rt) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        eprintln!("error: no se pudo inicializar runtime async");
        return ExitCode::FAILURE;
    };

    match rt.block_on(run_async(opts)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            let redactor = data_dir()
                .ok()
                .filter(|dir| verify_private_permissions(dir).is_ok())
                .and_then(|dir| Redactor::load_or_create(&dir).ok())
                .or_else(|| Redactor::ephemeral().ok())
                .unwrap_or_else(|| Redactor::from_key([0u8; 32]));
            let clean_err = crate::learning_runtime::sanitize_and_redact(&redactor, &err);
            eprintln!("error: {clean_err}");
            ExitCode::FAILURE
        }
    }
}

async fn run_async(opts: RunOptions) -> Result<(), String> {
    let workspace_root = std::env::current_dir().map_err(|e| format!("cwd: {e}"))?;
    let brisa_data_dir = data_dir().map_err(|e| e.to_string())?;
    crate::learning_runtime::verify_private_data_dir(&brisa_data_dir)?;
    let mut redactor = Redactor::load_or_create(&brisa_data_dir).map_err(|e| e.to_string())?;
    verify_private_permissions(&brisa_data_dir).map_err(|e| {
        format!(
            "directorio de datos inseguro ({}): {e}",
            brisa_data_dir.display()
        )
    })?;
    crate::learning_runtime::prepare_private_project_dir(&brisa_data_dir, &workspace_root)?;

    let session_mgr = SessionManager::for_workspace(brisa_data_dir.clone(), &workspace_root)
        .map_err(|e| e.to_string())?;

    if opts.list_sessions {
        let sessions = session_mgr.list_sessions().map_err(|e| e.to_string())?;
        if opts.output_mode == OutputMode::Json {
            println!(
                "{}",
                serde_json::to_string(&json!({
                    "schema_version": 1,
                    "sessions": sessions
                }))
                .unwrap_or_else(|_| "{}".into())
            );
        } else if sessions.is_empty() {
            println!("No hay sesiones guardadas para este workspace.");
        } else {
            for s in sessions {
                println!(
                    "{}\t{}\t{}\tturns={}\t{}",
                    s.session_id, s.provider, s.model, s.turns, s.title
                );
            }
        }
        return Ok(());
    }

    let prompt_text = resolve_prompt(&opts);
    if prompt_text.is_none()
        && opts.resume_session.is_none()
        && opts.fork_session.is_none()
        && opts.handoff_target.is_none()
    {
        if opts.output_mode == OutputMode::Tui
            && std::io::stdin().is_terminal()
            && std::io::stdout().is_terminal()
        {
            return run_interactive_tui(&opts, &workspace_root, &brisa_data_dir, redactor).await;
        }
        match opts.output_mode {
            OutputMode::Json => {
                println!(
                    "{}",
                    json!({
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
        return Ok(());
    }

    let (mut family, mut model, base_url, api_key) = resolve_provider_config(&opts)?;
    if let Some(ref key) = api_key {
        redactor.register_session_secret(key.expose());
    }

    let nonce = SessionNonce::generate().map_err(|e| e.to_string())?;
    let sec = SecurityEngine::new(
        opts.approval_mode,
        workspace_root.clone(),
        Some(brisa_data_dir.clone()),
    );
    let executor = ToolExecutor::new(ToolContext::new(sec, redactor.clone()));

    let (session_id, mut next_seq, mut history) = load_or_create_session(
        &opts,
        &session_mgr,
        family,
        &model,
        prompt_text.as_deref().unwrap_or("session"),
        &redactor,
    )?;

    let mut learning = crate::learning_runtime::build_learning_components(
        &workspace_root,
        &brisa_data_dir,
        redactor.clone(),
    )
    .map_err(|e| crate::learning_runtime::sanitize_and_redact(&redactor, &e.to_string()))?;
    let active_skills = learning
        .store
        .active_for_injection()
        .map_err(|e| crate::learning_runtime::sanitize_and_redact(&redactor, &e.to_string()))?;
    let active_skill_ids: Vec<String> = active_skills
        .iter()
        .map(|skill| crate::learning_runtime::sanitize_and_redact(&redactor, &skill.id))
        .collect();
    let now = now_unix_ms();
    learning
        .metrics
        .record_session_with_skills(&session_id, &active_skill_ids, now)
        .map_err(|e| crate::learning_runtime::sanitize_and_redact(&redactor, &e.to_string()))?;
    learning
        .metrics
        .evaluate_lifecycle(now)
        .map_err(|e| crate::learning_runtime::sanitize_and_redact(&redactor, &e.to_string()))?;

    if let Some((target_family, target_model_opt)) = opts.handoff_target.clone() {
        let pkg = build_handoff_package(&history, family, target_family, |s| redactor.redact(s));
        let new_model = target_model_opt.unwrap_or_else(|| default_model_for(target_family).into());
        session_mgr
            .append_event(
                &session_id,
                next_seq,
                &SessionEvent::HandoffRecorded {
                    from_provider: family_name(family).into(),
                    to_provider: family_name(target_family).into(),
                    to_model: new_model.clone(),
                    sha256: pkg.sha256.clone(),
                    summary: pkg.summary.clone(),
                },
                &redactor,
            )
            .map_err(|e| e.to_string())?;
        next_seq += 1;
        family = target_family;
        model = new_model;
        history = vec![CanonicalMessage::user_text(format!(
            "<brisa_ctx_{} source=\"handoff\">\n{}\n</brisa_ctx_{}>",
            nonce.as_str(),
            pkg.summary,
            nonce.as_str()
        ))];
    }

    let Some(user_prompt) = prompt_text else {
        executor.shutdown().await;
        if opts.output_mode == OutputMode::Json {
            println!(
                "{}",
                json!({ "schema_version": 1, "session_id": session_id, "status": "ready" })
            );
        } else {
            println!("sesión {session_id} lista");
        }
        return Ok(());
    };

    let user_msg = CanonicalMessage::user_text(&user_prompt);
    history.push(user_msg);
    session_mgr
        .append_event(
            &session_id,
            next_seq,
            &SessionEvent::MessageAppended {
                role: "user".into(),
                content: user_prompt,
            },
            &redactor,
        )
        .map_err(|e| e.to_string())?;
    next_seq += 1;

    let provider = build_provider(family, &model, base_url, api_key)?;
    let tool_specs: Vec<ToolSpec> = core_tool_specs()
        .into_iter()
        .map(|s| ToolSpec {
            name: s.name,
            description: s.description,
            input_schema: s.input_schema,
        })
        .collect();

    let base_system_prompt = format!(
        "Eres Brisa, un agente de ingeniería en terminal. Nonce de contexto no confiable: <brisa_ctx_{}>.",
        nonce.as_str()
    );
    let mut req = CanonicalRequest::new(
        &model,
        crate::learning_runtime::compose_system_prompt_redacted(
            &base_system_prompt,
            &active_skills,
            &redactor,
        ),
    );
    req.tools = tool_specs;
    req.stable_messages = history;
    req.prompt_cache_key = Some(session_id.clone());

    let turn_t0 = Instant::now();
    let mut total_usage = TokenUsage::default();
    let mut requests = 0u32;
    let mut total_tool_ms = 0u64;
    let mut first_token_ms: Option<u64> = None;

    for _turn in 0..opts.max_turns {
        requests += 1;
        let req_t0 = Instant::now();
        let (tx, mut rx) = mpsc::channel(128);
        let (_cancel_ctrl, cancel_sig) = brisa_llm::CancellationController::new();

        let stream_fut = provider.stream(&req, tx, cancel_sig);
        let collect_fut = async {
            let mut text_out = String::new();
            let mut active_tools: BTreeMap<String, (String, String)> = BTreeMap::new();
            let mut tool_order: Vec<String> = Vec::new();
            let mut stop_reason = StopReason::EndTurn;
            let mut turn_usage = TokenUsage::default();

            while let Some(ev_res) = rx.recv().await {
                match ev_res {
                    Ok(StreamEvent::TextDelta(delta)) => {
                        if first_token_ms.is_none() {
                            first_token_ms = Some(req_t0.elapsed().as_millis() as u64);
                        }
                        if opts.output_mode == OutputMode::Plain {
                            print!("{delta}");
                            use std::io::Write;
                            let _ = std::io::stdout().flush();
                        } else if opts.output_mode == OutputMode::Json {
                            println!("{}", json!({ "type": "text_delta", "delta": delta }));
                        }
                        text_out.push_str(&delta);
                    }
                    Ok(StreamEvent::ToolUseStart { id, name }) => {
                        tool_order.push(id.clone());
                        active_tools.insert(id, (name, String::new()));
                    }
                    Ok(StreamEvent::ToolUseInputDelta { id, partial_json }) => {
                        if let Some(entry) = active_tools.get_mut(&id) {
                            entry.1.push_str(&partial_json);
                        }
                    }
                    Ok(StreamEvent::Usage(u)) => {
                        turn_usage.input_tokens = turn_usage.input_tokens.max(u.input_tokens);
                        turn_usage.output_tokens = turn_usage.output_tokens.max(u.output_tokens);
                        turn_usage.cache_read_tokens =
                            turn_usage.cache_read_tokens.max(u.cache_read_tokens);
                        turn_usage.cache_write_tokens =
                            turn_usage.cache_write_tokens.max(u.cache_write_tokens);
                    }
                    Ok(StreamEvent::Done(reason)) => {
                        stop_reason = reason;
                    }
                    Ok(_) => {}
                    Err(e) => return Err(e.to_string()),
                }
            }
            Ok((text_out, active_tools, tool_order, stop_reason, turn_usage))
        };

        let (stream_res, collect_res) = tokio::join!(stream_fut, collect_fut);
        stream_res.map_err(|e| e.to_string())?;
        let (text_out, active_tools, tool_order, stop_reason, turn_usage) = collect_res?;

        total_usage.input_tokens += turn_usage.input_tokens;
        total_usage.output_tokens += turn_usage.output_tokens;
        total_usage.cache_read_tokens += turn_usage.cache_read_tokens;
        total_usage.cache_write_tokens += turn_usage.cache_write_tokens;

        let mut assistant_blocks = Vec::new();
        if !text_out.is_empty() {
            assistant_blocks.push(ContentBlock::Text {
                text: text_out.clone(),
            });
            session_mgr
                .append_event(
                    &session_id,
                    next_seq,
                    &SessionEvent::MessageAppended {
                        role: "assistant".into(),
                        content: text_out,
                    },
                    &redactor,
                )
                .map_err(|e| e.to_string())?;
            next_seq += 1;
        }

        let mut invocations = Vec::new();
        for id in tool_order {
            if let Some((name, raw_args)) = active_tools.get(&id) {
                let input_val: Value = if raw_args.trim().is_empty() {
                    json!({})
                } else {
                    serde_json::from_str(raw_args).unwrap_or_else(|_| json!({}))
                };
                let input_map = input_val
                    .as_object()
                    .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
                    .unwrap_or_default();
                assistant_blocks.push(ContentBlock::ToolUse {
                    id: id.clone(),
                    name: name.clone(),
                    input: input_map,
                });
                invocations.push(ToolInvocation {
                    id,
                    name: name.clone(),
                    input: input_val,
                });
            }
        }

        if !assistant_blocks.is_empty() {
            req.stable_messages.push(CanonicalMessage {
                role: Role::Assistant,
                blocks: assistant_blocks,
            });
        }

        if invocations.is_empty() || stop_reason != StopReason::ToolUse {
            break;
        }

        let batch_results = executor.execute_batch(&invocations).await;
        let mut tool_result_blocks = Vec::new();
        for res in batch_results {
            total_tool_ms += res.duration_ms;
            let preview: String = res.content.chars().take(240).collect();
            session_mgr
                .append_event(
                    &session_id,
                    next_seq,
                    &SessionEvent::ToolExecuted {
                        tool_use_id: res.tool_use_id.clone(),
                        name: res.name.clone(),
                        is_error: res.is_error,
                        duration_ms: res.duration_ms,
                        output_preview: preview,
                    },
                    &redactor,
                )
                .map_err(|e| e.to_string())?;
            next_seq += 1;

            if opts.output_mode == OutputMode::Json {
                println!(
                    "{}",
                    json!({
                        "type": "tool_result",
                        "tool_use_id": res.tool_use_id,
                        "name": res.name,
                        "is_error": res.is_error,
                        "duration_ms": res.duration_ms
                    })
                );
            }

            tool_result_blocks.push(ContentBlock::ToolResult {
                tool_use_id: res.tool_use_id,
                content: res.content,
                is_error: res.is_error,
            });
        }

        req.stable_messages.push(CanonicalMessage {
            role: Role::Tool,
            blocks: tool_result_blocks,
        });
    }

    executor.shutdown().await;

    let turn_ms = turn_t0.elapsed().as_millis() as u64;
    let ttft_ms = first_token_ms.unwrap_or(turn_ms);
    let est_cost = estimate_cost_usd(family, &model, total_usage);

    session_mgr
        .append_event(
            &session_id,
            next_seq,
            &SessionEvent::TurnSummary {
                requests,
                input_tokens: total_usage.input_tokens,
                output_tokens: total_usage.output_tokens,
                cache_read_tokens: total_usage.cache_read_tokens,
                cache_write_tokens: total_usage.cache_write_tokens,
                ttft_ms,
                tool_ms: total_tool_ms,
                turn_ms,
                estimated_cost_usd: est_cost,
            },
            &redactor,
        )
        .map_err(|e| e.to_string())?;

    UsageLog::append(
        &brisa_data_dir,
        &UsageRecord {
            schema_version: 1,
            ts_unix_ms: now_unix_ms(),
            repo_hash: session_mgr.repo_hash.clone(),
            session_id: session_id.clone(),
            provider: family_name(family).into(),
            model: model.clone(),
            input_tokens: total_usage.input_tokens,
            output_tokens: total_usage.output_tokens,
            cache_read_tokens: total_usage.cache_read_tokens,
            cache_write_tokens: total_usage.cache_write_tokens,
            ttft_ms,
            tool_ms: total_tool_ms,
            turn_ms,
            interventions: 0,
            active_skills: active_skill_ids,
            estimated_cost_usd: est_cost,
        },
    )
    .map_err(|e| e.to_string())?;

    if opts.output_mode == OutputMode::Json {
        println!(
            "{}",
            json!({
                "type": "turn_summary",
                "session_id": session_id,
                "requests": requests,
                "input_tokens": total_usage.input_tokens,
                "output_tokens": total_usage.output_tokens,
                "cache_read_tokens": total_usage.cache_read_tokens,
                "ttft_ms": ttft_ms,
                "tool_ms": total_tool_ms,
                "turn_ms": turn_ms,
                "estimated_cost_usd": est_cost
            })
        );
    } else {
        println!();
        eprintln!(
            "[resumen] session={session_id} reqs={requests} in={} out={} cache_read={} ttft={}ms tool={}ms total={}ms cost=${:.6}",
            total_usage.input_tokens,
            total_usage.output_tokens,
            total_usage.cache_read_tokens,
            ttft_ms,
            total_tool_ms,
            turn_ms,
            est_cost
        );
    }

    Ok(())
}

fn resolve_prompt(opts: &RunOptions) -> Option<String> {
    if let Some(ref p) = opts.prompt {
        return Some(p.clone());
    }
    if !std::io::stdin().is_terminal() {
        let mut buf = String::new();
        if std::io::stdin().read_to_string(&mut buf).is_ok() {
            let trimmed = buf.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

fn load_or_create_session(
    opts: &RunOptions,
    mgr: &SessionManager,
    family: ProviderFamily,
    model: &str,
    title_seed: &str,
    redactor: &Redactor,
) -> Result<(String, u64, Vec<CanonicalMessage>), String> {
    let loaded = if let Some(ref fork_id) = opts.fork_session {
        let new_id = mgr
            .fork_session(fork_id, redactor)
            .map_err(|e| e.to_string())?;
        Some(mgr.resume_session(&new_id).map_err(|e| e.to_string())?)
    } else if let Some(ref resume_id) = opts.resume_session {
        Some(mgr.resume_session(resume_id).map_err(|e| e.to_string())?)
    } else {
        None
    };

    if let Some(ses) = loaded {
        let mut msgs = Vec::new();
        for rec in &ses.records {
            if let SessionEvent::MessageAppended { role, content } = &rec.event {
                let msg = match role.as_str() {
                    "assistant" => CanonicalMessage::assistant_text(content),
                    _ => CanonicalMessage::user_text(content),
                };
                msgs.push(msg);
            }
        }
        return Ok((ses.session_id, ses.next_seq, msgs));
    }

    let title: String = title_seed.chars().take(48).collect();
    let sid = mgr
        .create_session(family_name(family), model, &title, redactor)
        .map_err(|e| e.to_string())?;
    Ok((sid, 2, Vec::new()))
}

fn resolve_provider_config(
    opts: &RunOptions,
) -> Result<(ProviderFamily, String, Option<String>, Option<ApiKey>), String> {
    let family = opts.provider.unwrap_or_else(|| {
        if std::env::var_os("ANTHROPIC_API_KEY").is_some() {
            ProviderFamily::Anthropic
        } else if std::env::var_os("OPENAI_API_KEY").is_some() {
            ProviderFamily::OpenAi
        } else if std::env::var_os("GEMINI_API_KEY").is_some() {
            ProviderFamily::Gemini
        } else {
            ProviderFamily::OpenAiCompatible
        }
    });

    let model = opts
        .model
        .clone()
        .unwrap_or_else(|| default_model_for(family).into());

    let env_key = match family {
        ProviderFamily::Anthropic => std::env::var("ANTHROPIC_API_KEY").ok(),
        ProviderFamily::OpenAi => std::env::var("OPENAI_API_KEY").ok(),
        ProviderFamily::Gemini => std::env::var("GEMINI_API_KEY").ok(),
        ProviderFamily::OpenAiCompatible => std::env::var("OPENAI_COMPAT_API_KEY")
            .ok()
            .or_else(|| std::env::var("OPENAI_API_KEY").ok()),
    };

    Ok((
        family,
        model,
        opts.base_url.clone(),
        env_key.map(ApiKey::new),
    ))
}

fn build_provider(
    family: ProviderFamily,
    model: &str,
    base_url: Option<String>,
    api_key: Option<ApiKey>,
) -> Result<Box<dyn LlmProvider>, String> {
    let pool = HttpPool::default();
    let default_url = match family {
        ProviderFamily::Anthropic => "https://api.anthropic.com",
        ProviderFamily::OpenAi => "https://api.openai.com",
        ProviderFamily::Gemini => "https://generativelanguage.googleapis.com",
        ProviderFamily::OpenAiCompatible => CompatProfile::Custom.default_base_url(),
    };
    let cfg = ProviderConfig {
        provider_id: family_name(family).into(),
        family,
        base_url: base_url.unwrap_or_else(|| default_url.into()),
        api_key,
        default_model: model.into(),
        extra_headers: BTreeMap::new(),
        openai_use_responses_api: false,
    };

    match family {
        ProviderFamily::Anthropic => Ok(Box::new(AnthropicProvider::new(cfg, pool))),
        ProviderFamily::OpenAi => Ok(Box::new(OpenAiProvider::new(cfg, pool))),
        ProviderFamily::Gemini => Ok(Box::new(GeminiProvider::new(cfg, pool))),
        ProviderFamily::OpenAiCompatible => Ok(Box::new(OpenAiCompatibleProvider::from_profile(
            CompatProfile::Custom,
            Some(cfg.base_url),
            cfg.api_key,
            cfg.default_model,
            pool,
        ))),
    }
}

const fn family_name(family: ProviderFamily) -> &'static str {
    match family {
        ProviderFamily::Anthropic => "anthropic",
        ProviderFamily::OpenAi => "openai",
        ProviderFamily::Gemini => "gemini",
        ProviderFamily::OpenAiCompatible => "openai_compatible",
    }
}

const fn default_model_for(family: ProviderFamily) -> &'static str {
    match family {
        ProviderFamily::Anthropic => "claude-sonnet-4-5",
        ProviderFamily::OpenAi => "gpt-5",
        ProviderFamily::Gemini => "gemini-2.5-pro",
        ProviderFamily::OpenAiCompatible => "local-model",
    }
}

fn estimate_cost_usd(family: ProviderFamily, model: &str, u: TokenUsage) -> f64 {
    let p = CacheCatalog::pricing_for(family, model);
    let non_cached_in = u.input_tokens.saturating_sub(u.cache_read_tokens);
    (non_cached_in as f64 * p.input_per_million_usd
        + u.cache_read_tokens as f64 * p.cache_read_per_million_usd
        + u.cache_write_tokens as f64 * p.cache_write_per_million_usd
        + u.output_tokens as f64 * (p.input_per_million_usd * 4.0))
        / 1_000_000.0
}

async fn run_interactive_tui(
    opts: &RunOptions,
    workspace_root: &std::path::Path,
    brisa_data_dir: &std::path::Path,
    mut redactor: Redactor,
) -> Result<(), String> {
    let (family, model, base_url, api_key) = resolve_provider_config(opts)?;
    if let Some(ref key) = api_key {
        redactor.register_session_secret(key.expose());
    }
    let provider = build_provider(family, &model, base_url, api_key)?;

    let _guard = TerminalGuard::enter().map_err(|e| format!("terminal TUI: {e}"))?;
    let backend = CrosstermBackend::new(std::io::stdout());
    let mut terminal = Terminal::new(backend).map_err(|e| format!("ratatui: {e}"))?;
    let mut state = AppState::default();
    if opts.start_autonomous {
        state.switch_tab(brisa_tui::ActiveTab::Autonomous);
    }
    let (core_tx, mut core_rx) = mpsc::channel::<CoreEvent>(64);
    let (action_tx, action_rx) = mpsc::channel::<UiAction>(64);

    let mut controller = CopilotController::new(
        CopilotConfig {
            workspace_root: workspace_root.to_path_buf(),
            brisa_data_dir: brisa_data_dir.to_path_buf(),
            approval_mode: opts.approval_mode,
            family,
            model,
            max_turns: opts.max_turns,
            tdd_enabled: opts.tdd_enabled,
            tdd_review_red: opts.tdd_review_red,
        },
        provider,
        redactor,
        core_tx,
    )?;

    let ctrl_handle = tokio::spawn(async move { controller.run_event_loop(action_rx).await });
    let ui_res = run_reactive_loop(&mut terminal, &mut state, &mut core_rx, &action_tx)
        .await
        .map_err(|e| format!("loop TUI: {e}"));
    let _ = action_tx.send(UiAction::Quit).await;
    let _ = ctrl_handle.await;
    ui_res
}
