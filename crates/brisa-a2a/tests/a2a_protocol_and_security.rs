//! Pruebas integrales de protocolo A2A v1.0+ y seguridad (`KB-020`, `KB-021`, `CA-014`, `RNF-015`).

use brisa_a2a::{
    is_forbidden_ip, parse_and_validate_remote_url, start_a2a_server, validate_card_interfaces,
    A2aArtifact, A2aAuthToken, A2aBindTarget, A2aClient, A2aEndpoint, A2aError, A2aMessage,
    A2aPart, A2aServerConfig, A2aSseParser, AgentCard, AgentRegistry, BoxFuture, CallChain,
    CallChainKey, EvidenceArtifact, FactoryRole, SendMessageParams, SseLimits, SsrfPolicy,
    SupportedInterface, TaskContext, TaskHandler, TaskState, TaskStreamEvent, MAX_A2A_DEPTH,
    MAX_A2A_PAYLOAD_BYTES, MAX_EVIDENCE_ARTIFACT_BYTES,
};
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

struct DemoHandler;

impl TaskHandler for DemoHandler {
    fn handle<'a>(
        &'a self,
        ctx: TaskContext,
        params: SendMessageParams,
    ) -> BoxFuture<'a, Result<(), A2aError>> {
        Box::pin(async move {
            let input_text = params
                .message
                .parts
                .iter()
                .find_map(|p| match p {
                    A2aPart::Text { text } => Some(text.clone()),
                    _ => None,
                })
                .unwrap_or_default();

            ctx.set_state(TaskState::Working, Some("procesando orden".into()))
                .await?;

            if input_text.contains("ask_human") {
                ctx.set_state(TaskState::InputRequired, Some("confirma migración".into()))
                    .await?;
                return Ok(());
            }

            if input_text.contains("wait_cancel") {
                for _ in 0..40 {
                    if ctx.is_canceled() {
                        return Ok(());
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(25)).await;
                }
            }

            ctx.add_artifact(A2aArtifact {
                artifact_id: "art-1".into(),
                name: Some("resumen".into()),
                parts: vec![A2aPart::Text {
                    text: format!("ok: {input_text}"),
                }],
            })
            .await?;

            ctx.set_evidence(EvidenceArtifact {
                order_id: "ORD-1".into(),
                head_sha: "abc123def".into(),
                files_changed: 2,
                lines_added: 18,
                lines_removed: 4,
                risk_zone: "low".into(),
                e2e_passed: true,
                invariants_passed: true,
                holdout_passed: Some(true),
                mutation_survived: Some(0),
                cross_model_verdict: "approved".into(),
                trace_paths: vec!["traces/ord-1.jsonl".into()],
                created_at_unix: 1_700_000_000,
            })
            .await?;

            ctx.set_state(TaskState::Completed, Some("listo".into()))
                .await?;
            Ok(())
        })
    }
}

fn temp_data_dir(tag: &str) -> std::path::PathBuf {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let p = std::env::temp_dir().join(format!("brisa-a2a-test-{tag}-{}-{ts}", std::process::id()));
    std::fs::create_dir_all(&p).expect("create temp dir");
    p
}

#[tokio::test]
async fn agent_card_discovery_auth_send_get_and_cancel_loopback() {
    let data_dir = temp_data_dir("loopback");
    let token = A2aAuthToken::load_or_create(&data_dir).expect("token");
    let cc_key = CallChainKey::load_or_create(&data_dir).expect("callchain key");

    assert!(!FactoryRole::Coordinator.can_write_source());
    assert!(!FactoryRole::Verifier.can_write_source());
    assert!(FactoryRole::Implementer.can_write_source());

    let card = AgentCard::new(
        "brisa-local-worker",
        "Worker A2A de prueba",
        vec![SupportedInterface {
            url: "http://127.0.0.1:0/a2a".into(),
            protocol_binding: "JSONRPC".into(),
        }],
        Some(FactoryRole::Coordinator),
    );
    let registry = AgentRegistry::new(&data_dir).expect("registry");
    registry.upsert(card.clone()).expect("upsert card");
    assert_eq!(registry.list().expect("list").len(), 1);

    let srv = start_a2a_server(
        A2aServerConfig {
            card,
            auth_token: token.clone(),
            call_chain_key: cc_key.clone(),
            bind: A2aBindTarget::LoopbackTcp("127.0.0.1:0".parse().expect("addr")),
        },
        Arc::new(DemoHandler),
    )
    .await
    .expect("start server");

    let endpoint =
        A2aEndpoint::from_interface_url(&srv.endpoint_url, &SsrfPolicy::local_loopback_only())
            .expect("endpoint");

    // 1. Token inválido rechazado con Unauthorized.
    let bad_client = A2aClient::new(
        A2aAuthToken::from_raw("wrong-token").expect("tok"),
        SsrfPolicy::local_loopback_only(),
    );
    let bad_res = bad_client
        .send_message(
            &endpoint,
            SendMessageParams {
                task_id: None,
                context_id: None,
                message: A2aMessage::user_text("hola"),
                target_role: None,
            },
            None,
        )
        .await;
    assert!(matches!(bad_res, Err(A2aError::Unauthorized(_))));

    // 2. Descubrimiento + SendMessage + GetTask con token válido y CallChain HMAC.
    let client = A2aClient::new(token, SsrfPolicy::local_loopback_only());
    let fetched_card = client
        .fetch_agent_card(&endpoint)
        .await
        .expect("fetch card");
    assert_eq!(fetched_card.name, "brisa-local-worker");
    assert_eq!(fetched_card.brisa_role, Some(FactoryRole::Coordinator));

    let chain = CallChain::new_root("orchestrator", &cc_key)
        .expect("root")
        .advance("worker-1", &cc_key)
        .expect("hop 1");

    let status = client
        .send_message(
            &endpoint,
            SendMessageParams {
                task_id: None,
                context_id: Some("ctx-1".into()),
                message: A2aMessage::user_text("ejecutar tarea"),
                target_role: Some(FactoryRole::Verifier),
            },
            Some(&chain),
        )
        .await
        .expect("send_message");
    assert_eq!(status.state, TaskState::Completed);
    assert_eq!(status.artifacts.len(), 1);
    assert_eq!(
        status.evidence.as_ref().map(|e| e.head_sha.as_str()),
        Some("abc123def")
    );

    let fetched = client
        .get_task(&endpoint, &status.id, None)
        .await
        .expect("get_task");
    assert_eq!(fetched.id, status.id);

    // 3. Cancelación de tarea en curso.
    let tid = "task-cancel-1".to_string();
    let client_clone = client.clone();
    let ep_clone = endpoint.clone();
    let tid_clone = tid.clone();
    let stream_task = tokio::spawn(async move {
        let mut states = Vec::new();
        let _ = client_clone
            .stream_message(
                &ep_clone,
                SendMessageParams {
                    task_id: Some(tid_clone),
                    context_id: None,
                    message: A2aMessage::user_text("wait_cancel"),
                    target_role: None,
                },
                None,
                |_, ev| {
                    if let TaskStreamEvent::StatusUpdate { state, .. } = ev {
                        states.push(state);
                    }
                    Ok(())
                },
            )
            .await;
        states
    });

    tokio::time::sleep(std::time::Duration::from_millis(60)).await;
    let canceled = client
        .cancel_task(&endpoint, &tid, None)
        .await
        .expect("cancel_task");
    assert_eq!(canceled.state, TaskState::Canceled);

    let observed_states = stream_task.await.expect("join stream");
    assert!(observed_states.contains(&TaskState::Canceled));

    srv.shutdown().await;
    let _ = std::fs::remove_dir_all(&data_dir);
}

#[tokio::test]
async fn streaming_sse_and_resubscribe_work_over_local_ipc() {
    let data_dir = temp_data_dir("stream");
    let token = A2aAuthToken::load_or_create(&data_dir).expect("token");
    let cc_key = CallChainKey::load_or_create(&data_dir).expect("key");

    #[cfg(unix)]
    let bind = A2aBindTarget::UnixSocket(data_dir.join("a2a").join("worker.sock"));
    #[cfg(windows)]
    let bind = A2aBindTarget::NamedPipe(format!("brisa-test-{}", std::process::id()));

    let card = AgentCard::new(
        "brisa-ipc",
        "IPC Worker",
        vec![SupportedInterface {
            url: "https://example.com/a2a".into(),
            protocol_binding: "JSONRPC".into(),
        }],
        Some(FactoryRole::Implementer),
    );

    let srv = start_a2a_server(
        A2aServerConfig {
            card,
            auth_token: token.clone(),
            call_chain_key: cc_key,
            bind,
        },
        Arc::new(DemoHandler),
    )
    .await
    .expect("start ipc server");

    let endpoint = A2aEndpoint::from_interface_url(&srv.endpoint_url, &SsrfPolicy::local_ipc())
        .expect("ipc endpoint");
    let client = A2aClient::new(token, SsrfPolicy::local_ipc());

    let mut seen_states = Vec::new();
    let mut seen_artifacts = 0usize;
    let mut seen_evidence = false;

    client
        .stream_message(
            &endpoint,
            SendMessageParams {
                task_id: Some("task-stream-1".into()),
                context_id: Some("ctx-stream".into()),
                message: A2aMessage::user_text("build feature"),
                target_role: None,
            },
            None,
            |_, ev| {
                match ev {
                    TaskStreamEvent::StatusUpdate { state, .. } => seen_states.push(state),
                    TaskStreamEvent::ArtifactUpdate { .. } => seen_artifacts += 1,
                    TaskStreamEvent::EvidenceUpdate { .. } => seen_evidence = true,
                }
                Ok(())
            },
        )
        .await
        .expect("stream_message");

    assert!(seen_states.contains(&TaskState::Submitted));
    assert!(seen_states.contains(&TaskState::Working));
    assert!(seen_states.contains(&TaskState::Completed));
    assert_eq!(seen_artifacts, 1);
    assert!(seen_evidence);

    // Resubscribe recupera historial completo cuando last_event_id = None.
    let mut replayed = 0usize;
    client
        .resubscribe_task(&endpoint, "task-stream-1", None, None, |_, _| {
            replayed += 1;
            Ok(())
        })
        .await
        .expect("resubscribe");
    assert!(replayed >= 4);

    srv.shutdown().await;
    let _ = std::fs::remove_dir_all(&data_dir);
}

#[test]
fn anti_ssrf_blocks_private_loopback_cgnat_mapped_ipv6_and_unsafe_schemes() {
    let strict = SsrfPolicy::strict();

    let blocked_urls = [
        "http://example.com/a2a",
        "file:///etc/passwd",
        "ftp://example.com/card",
        "https://user:pass@example.com/a2a",
        "https://localhost/a2a",
        "https://127.0.0.1/a2a",
        "https://10.0.0.1/a2a",
        "https://172.16.5.4/a2a",
        "https://192.168.1.10/a2a",
        "https://169.254.169.254/latest/meta-data",
        "https://100.64.0.1/a2a",
        "https://[::1]/a2a",
        "https://[fc00::1]/a2a",
        "https://[fe80::1]/a2a",
        "https://[::ffff:127.0.0.1]/a2a",
        "https://[::ffff:10.0.0.1]/a2a",
        "https://[::ffff:169.254.169.254]/a2a",
        "https://[2001::1]/a2a",
        "https://[2002:7f00:1::]/a2a",
        "https://[64:ff9b::10.0.0.1]/a2a",
        "unix:///tmp/evil.sock",
        "pipe://evil",
    ];
    for url in blocked_urls {
        assert!(
            A2aEndpoint::from_interface_url(url, &strict).is_err(),
            "debió bloquear {url}"
        );
    }

    assert!(parse_and_validate_remote_url("https://agents.example.org/a2a", &strict).is_ok());

    let mapped: IpAddr = "::ffff:192.168.1.1".parse().expect("ip");
    assert!(is_forbidden_ip(mapped));
    let public_v4: IpAddr = "93.184.216.34".parse().expect("ip");
    assert!(!is_forbidden_ip(public_v4));

    // AgentCard con supportedInterfaces apuntando a IP privada o IPC bajo política estricta debe fallar.
    let bad_card = AgentCard::new(
        "evil",
        "SSRF card",
        vec![SupportedInterface {
            url: "https://169.254.169.254/a2a".into(),
            protocol_binding: "JSONRPC".into(),
        }],
        None,
    );
    assert!(matches!(
        validate_card_interfaces(&bad_card, &strict),
        Err(A2aError::ForbiddenSsrf(_))
    ));

    let ipc_pivot_card = AgentCard::new(
        "evil-ipc",
        "IPC pivot card",
        vec![SupportedInterface {
            url: "unix:///tmp/other.sock".into(),
            protocol_binding: "JSONRPC".into(),
        }],
        None,
    );
    assert!(matches!(
        validate_card_interfaces(&ipc_pivot_card, &strict),
        Err(A2aError::ForbiddenSsrf(_))
    ));
}

#[test]
fn call_chain_hmac_blocks_tampering_cycles_and_excessive_depth() {
    let key = CallChainKey::from_bytes([7u8; 32]);
    let mut chain = CallChain::new_root("a0", &key).expect("root");
    for i in 1..=MAX_A2A_DEPTH {
        chain = chain.advance(format!("a{i}"), &key).expect("advance");
    }
    assert!(chain.verify(&key).is_ok());

    // Exceder MAX_A2A_DEPTH (4) debe fallar.
    assert!(matches!(
        chain.advance("a5", &key),
        Err(A2aError::DepthOrCycle(_))
    ));

    // Ciclo a0 -> a1 -> a0 debe fallar.
    let c1 = CallChain::new_root("a0", &key)
        .expect("root")
        .advance("a1", &key)
        .expect("a1");
    assert!(matches!(
        c1.advance("a0", &key),
        Err(A2aError::DepthOrCycle(_))
    ));

    // Manipular hops sin firma válida debe fallar.
    let mut tampered = c1.clone();
    tampered.hops[1] = "attacker".into();
    assert!(matches!(
        tampered.verify(&key),
        Err(A2aError::DepthOrCycle(_))
    ));
}

#[test]
fn budgets_enforce_payload_sse_and_evidence_limits() {
    // 1. EvidenceArtifact > 16 KiB rechazado.
    let oversized_ev = EvidenceArtifact {
        order_id: "ORD-BIG".into(),
        head_sha: "deadbeef".into(),
        files_changed: 1,
        lines_added: 1,
        lines_removed: 0,
        risk_zone: "low".into(),
        e2e_passed: true,
        invariants_passed: true,
        holdout_passed: None,
        mutation_survived: None,
        cross_model_verdict: "x".repeat(MAX_EVIDENCE_ARTIFACT_BYTES + 100),
        trace_paths: Vec::new(),
        created_at_unix: 0,
    };
    assert!(matches!(
        oversized_ev.validate_budget(),
        Err(A2aError::PayloadTooLarge(_))
    ));

    // 2. JSON-RPC payload > 1 MiB rechazado.
    let huge = vec![b' '; MAX_A2A_PAYLOAD_BYTES + 1];
    assert!(matches!(
        brisa_a2a::parse_jsonrpc_request(&huge),
        Err(A2aError::PayloadTooLarge(_))
    ));

    // 3. Evento SSE > 1 MiB rechazado.
    let mut sse = A2aSseParser::new(SseLimits::default());
    let mut big_line = Vec::with_capacity(MAX_A2A_PAYLOAD_BYTES + 64);
    big_line.extend_from_slice(b"data: ");
    big_line.extend(std::iter::repeat_n(b'a', MAX_A2A_PAYLOAD_BYTES + 10));
    big_line.extend_from_slice(b"\n\n");
    assert!(matches!(
        sse.feed(&big_line),
        Err(A2aError::StreamLimitExceeded(_))
    ));

    // 4. Token Debug nunca expone el secreto.
    let tok = A2aAuthToken::from_raw("super-secret-a2a-token").expect("tok");
    let dbg = format!("{tok:?}");
    assert!(!dbg.contains("super-secret"));
    assert!(dbg.contains("REDACTED"));
}

#[tokio::test]
async fn server_rejects_oversized_http_body_and_invalid_call_chain() {
    let data_dir = temp_data_dir("http-bounds");
    let token = A2aAuthToken::load_or_create(&data_dir).expect("token");
    let cc_key = CallChainKey::load_or_create(&data_dir).expect("key");
    let card = AgentCard::new(
        "bounds",
        "Bounds test",
        vec![SupportedInterface {
            url: "http://127.0.0.1:0/a2a".into(),
            protocol_binding: "JSONRPC".into(),
        }],
        None,
    );
    let srv = start_a2a_server(
        A2aServerConfig {
            card,
            auth_token: token.clone(),
            call_chain_key: cc_key,
            bind: A2aBindTarget::LoopbackTcp("127.0.0.1:0".parse().expect("addr")),
        },
        Arc::new(DemoHandler),
    )
    .await
    .expect("srv");

    let endpoint =
        A2aEndpoint::from_interface_url(&srv.endpoint_url, &SsrfPolicy::local_loopback_only())
            .expect("ep");
    let client = A2aClient::new(token, SsrfPolicy::local_loopback_only());

    // CallChain firmada con clave equivocada es rechazada por el servidor.
    let wrong_key = CallChainKey::from_bytes([99u8; 32]);
    let bad_chain = CallChain::new_root("rogue", &wrong_key).expect("chain");
    let res = client
        .send_message(
            &endpoint,
            SendMessageParams {
                task_id: None,
                context_id: None,
                message: A2aMessage::user_text("hi"),
                target_role: None,
            },
            Some(&bad_chain),
        )
        .await;
    assert!(matches!(res, Err(A2aError::DepthOrCycle(_))));

    srv.shutdown().await;
    let _ = std::fs::remove_dir_all(&data_dir);
}

#[test]
fn loopback_tcp_bind_rejects_non_loopback() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("rt");
    let data_dir = temp_data_dir("non-loopback");
    let token = A2aAuthToken::load_or_create(&data_dir).expect("token");
    let cc_key = CallChainKey::load_or_create(&data_dir).expect("key");
    let card = AgentCard::new(
        "bad-bind",
        "Bad bind",
        vec![SupportedInterface {
            url: "https://example.com/a2a".into(),
            protocol_binding: "JSONRPC".into(),
        }],
        None,
    );
    let addr: SocketAddr = "0.0.0.0:9090".parse().expect("addr");
    let res = rt.block_on(start_a2a_server(
        A2aServerConfig {
            card,
            auth_token: token,
            call_chain_key: cc_key,
            bind: A2aBindTarget::LoopbackTcp(addr),
        },
        Arc::new(DemoHandler),
    ));
    assert!(matches!(res, Err(A2aError::ForbiddenSsrf(_))));
    let _ = std::fs::remove_dir_all(&data_dir);
}
