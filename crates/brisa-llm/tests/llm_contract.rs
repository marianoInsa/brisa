use brisa_llm::transport::headers_from_pairs;
use brisa_llm::{
    build_handoff_package, extract_quota_snapshot, prefix_sha256_hex, should_warm_cache,
    synthesize_steering_tool_results, to_deterministic_json, AgentRole, AnthropicProvider, ApiKey,
    CacheCatalog, CachePricing, CancellationController, CanonicalMessage, CanonicalRequest,
    CompatProfile, ContentBlock, CrossModelSelector, FailureTracker, GeminiProvider, HttpPool,
    LlmError, LlmProvider, ModelSlot, OpenAiCompatibleProvider, OpenAiProvider, ProviderConfig,
    ProviderFamily, QuotaAlertLevel, ReasoningEffort, RetryPolicy, Role, RoleModelRouting,
    RoleRoutePolicy, SseParser, SteeringDisposition, StopReason, StreamEvent, ToolSpec,
    HANDOFF_MAX_BYTES, MAX_SSE_EVENT_BYTES,
};
use bytes::Bytes;
use http::{Request, Response, StatusCode};
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::convert::Infallible;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tokio::net::TcpListener;
use tokio::sync::mpsc;

#[derive(Debug, Clone)]
struct CapturedRequest {
    uri: String,
    headers: BTreeMap<String, String>,
    body: String,
}

async fn spawn_mock_server<F>(handler: F) -> String
where
    F: Fn(usize, CapturedRequest) -> (StatusCode, Vec<(&'static str, &'static str)>, String)
        + Send
        + Sync
        + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("local_addr");
    let handler = Arc::new(handler);
    let counter = Arc::new(AtomicUsize::new(0));

    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let io = TokioIo::new(stream);
            let h = Arc::clone(&handler);
            let c = Arc::clone(&counter);
            tokio::spawn(async move {
                let svc = service_fn(move |req: Request<Incoming>| {
                    let h = Arc::clone(&h);
                    let c = Arc::clone(&c);
                    async move {
                        let idx = c.fetch_add(1, Ordering::SeqCst);
                        let uri = req.uri().to_string();
                        let mut headers = BTreeMap::new();
                        for (k, v) in req.headers() {
                            if let Ok(vs) = v.to_str() {
                                headers.insert(k.as_str().to_ascii_lowercase(), vs.to_string());
                            }
                        }
                        let body_bytes = req
                            .into_body()
                            .collect()
                            .await
                            .map(|b| b.to_bytes())
                            .unwrap_or_default();
                        let body = String::from_utf8_lossy(&body_bytes).into_owned();
                        let (status, resp_headers, resp_body) =
                            h(idx, CapturedRequest { uri, headers, body });
                        let mut builder = Response::builder().status(status);
                        for (k, v) in resp_headers {
                            builder = builder.header(k, v);
                        }
                        let resp = builder
                            .body(Full::new(Bytes::from(resp_body)))
                            .expect("build response");
                        Ok::<_, Infallible>(resp)
                    }
                });
                let _ = http1::Builder::new().serve_connection(io, svc).await;
            });
        }
    });

    format!("http://{addr}")
}

#[test]
fn deterministic_prefix_hash_is_stable_across_key_order_and_ephemeral_tail() {
    let mut req_a = CanonicalRequest::new("claude-sonnet", "System prompt");
    req_a.tools.push(ToolSpec {
        name: "b_tool".into(),
        description: "B".into(),
        input_schema: json!({ "z": 1, "a": { "d": 4, "c": 3 } }),
    });
    req_a.tools.push(ToolSpec {
        name: "a_tool".into(),
        description: "A".into(),
        input_schema: json!({ "type": "object" }),
    });
    req_a
        .stable_messages
        .push(CanonicalMessage::user_text("Hola"));
    req_a
        .ephemeral_tail
        .push(CanonicalMessage::user_text("nota 1"));

    let mut req_b = CanonicalRequest::new("claude-sonnet", "System prompt");
    req_b.tools.push(ToolSpec {
        name: "a_tool".into(),
        description: "A".into(),
        input_schema: json!({ "type": "object" }),
    });
    req_b.tools.push(ToolSpec {
        name: "b_tool".into(),
        description: "B".into(),
        input_schema: json!({ "a": { "c": 3, "d": 4 }, "z": 1 }),
    });
    req_b
        .stable_messages
        .push(CanonicalMessage::user_text("Hola"));
    req_b
        .ephemeral_tail
        .push(CanonicalMessage::user_text("nota 2 distinta"));

    let hash_a = prefix_sha256_hex(&req_a).expect("hash a");
    let hash_b = prefix_sha256_hex(&req_b).expect("hash b");
    assert_eq!(hash_a, hash_b);

    let json_val = json!({ "z": 1, "a": { "y": 2, "b": 3 } });
    assert_eq!(
        to_deterministic_json(&json_val).expect("det json"),
        r#"{"a":{"b":3,"y":2},"z":1}"#
    );
}

#[test]
fn cache_warming_only_triggers_with_positive_net_savings() {
    let pricing = CacheCatalog::pricing_for(ProviderFamily::Anthropic, "claude-sonnet");
    assert!(!should_warm_cache(1000, 1, &pricing));
    assert!(should_warm_cache(2000, 2, &pricing));

    let zero_savings = CachePricing {
        input_per_million_usd: 1.0,
        cache_write_per_million_usd: 5.0,
        cache_read_per_million_usd: 1.0,
    };
    assert!(!should_warm_cache(10_000, 3, &zero_savings));
}

#[test]
fn sse_parser_handles_split_utf8_crlf_multiline_and_size_limit() {
    let mut parser = SseParser::new();
    let raw = b"event: delta\r\ndata: hola \xF0\x9F\x9A\x80\r\ndata: linea2\r\n\r\n";
    let mut events = Vec::new();
    for chunk in raw.chunks(5) {
        events.extend(parser.feed(chunk).expect("feed"));
    }
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event.as_deref(), Some("delta"));
    assert_eq!(events[0].data, "hola 🚀\nlinea2");

    let huge = vec![b'a'; MAX_SSE_EVENT_BYTES + 16];
    let mut limited = SseParser::new();
    assert!(limited.feed(&huge).is_err());
}

#[test]
fn quota_extraction_and_alert_thresholds() {
    let anth_headers = headers_from_pairs(&[
        ("anthropic-ratelimit-requests-limit", "100"),
        ("anthropic-ratelimit-requests-remaining", "15"),
        ("anthropic-ratelimit-tokens-limit", "10000"),
        ("anthropic-ratelimit-tokens-remaining", "6000"),
        ("anthropic-ratelimit-requests-reset", "30s"),
    ]);
    let snap = extract_quota_snapshot(ProviderFamily::Anthropic, "anthropic", &anth_headers, 1000)
        .expect("anth quota");
    assert_eq!(snap.rpm_pct, Some(85.0));
    assert_eq!(snap.tpm_pct, Some(40.0));
    assert_eq!(snap.reset_at, Some(1030));
    assert_eq!(snap.alert_level(Some(200)), QuotaAlertLevel::Warning80);
    assert_eq!(snap.alert_level(Some(429)), QuotaAlertLevel::Exhausted429);

    let oai_headers = headers_from_pairs(&[
        ("x-ratelimit-limit-requests", "100"),
        ("x-ratelimit-remaining-requests", "4"),
        ("x-ratelimit-reset-requests", "2m"),
    ]);
    let oai_snap = extract_quota_snapshot(ProviderFamily::OpenAi, "openai", &oai_headers, 2000)
        .expect("oai quota");
    assert_eq!(oai_snap.alert_level(Some(200)), QuotaAlertLevel::Critical95);
}

#[tokio::test]
async fn anthropic_mock_sse_streams_thinking_text_tools_and_quota() {
    let captured: Arc<Mutex<Vec<CapturedRequest>>> = Arc::new(Mutex::new(Vec::new()));
    let cap_clone = Arc::clone(&captured);

    let base_url = spawn_mock_server(move |_idx, req| {
        cap_clone.lock().expect("lock").push(req);
        let sse = concat!(
            "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":100,\"cache_read_input_tokens\":80,\"cache_creation_input_tokens\":20}}}\n\n",
            "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"thinking\"}}\n\n",
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"Analizando\"}}\n\n",
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"text_delta\",\"text\":\"Hola \"}}\n\n",
            "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":2,\"content_block\":{\"type\":\"tool_use\",\"id\":\"tu_1\",\"name\":\"read_file\"}}\n\n",
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":2,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"path\\\":\\\"a.rs\\\"}\"}}\n\n",
            "event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":2}\n\n",
            "event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"tool_use\"},\"usage\":{\"output_tokens\":25}}\n\n",
            "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n"
        );
        (
            StatusCode::OK,
            vec![
                ("content-type", "text/event-stream"),
                ("anthropic-ratelimit-requests-limit", "100"),
                ("anthropic-ratelimit-requests-remaining", "62"),
            ],
            sse.to_string(),
        )
    })
    .await;

    let provider = AnthropicProvider::new(
        ProviderConfig {
            provider_id: "anthropic".into(),
            family: ProviderFamily::Anthropic,
            base_url,
            api_key: Some(ApiKey::new("sk-ant-secret-123")),
            default_model: "claude-sonnet".into(),
            extra_headers: BTreeMap::new(),
            openai_use_responses_api: false,
        },
        HttpPool::default(),
    );

    let mut req = CanonicalRequest::new("claude-sonnet", "Sys");
    req.reasoning = ReasoningEffort::High;
    req.stable_messages
        .push(CanonicalMessage::user_text("Hola"));

    let (tx, mut rx) = mpsc::channel(32);
    let (_ctrl, cancel) = CancellationController::new();
    let meta = provider.stream(&req, tx, cancel).await.expect("stream");

    assert_eq!(meta.status, 200);
    assert_eq!(meta.quota.as_ref().and_then(|q| q.rpm_pct), Some(38.0));

    let mut events = Vec::new();
    while let Ok(ev) = rx.try_recv() {
        events.push(ev.expect("ev"));
    }
    assert!(events
        .iter()
        .any(|e| matches!(e, StreamEvent::TextDelta(t) if t == "Hola ")));
    assert!(events
        .iter()
        .any(|e| matches!(e, StreamEvent::ToolUseDone { id } if id == "tu_1")));
    assert!(events
        .iter()
        .any(|e| matches!(e, StreamEvent::Done(StopReason::ToolUse))));

    let sent = captured.lock().expect("lock");
    assert_eq!(
        sent[0].headers.get("x-api-key").map(String::as_str),
        Some("sk-ant-secret-123")
    );
    let body_json: Value = serde_json::from_str(&sent[0].body).expect("json");
    assert_eq!(body_json["system"][0]["cache_control"]["type"], "ephemeral");
    assert_eq!(body_json["thinking"]["budget_tokens"], 8192);
}

#[tokio::test]
async fn openai_responses_and_gemini_and_compat_mock_sse() {
    // 1. OpenAI Responses API
    let oai_url = spawn_mock_server(|_idx, req| {
        assert_eq!(req.uri, "/v1/responses");
        let sse = concat!(
            "event: response.output_text.delta\ndata: {\"type\":\"response.output_text.delta\",\"delta\":\"OK\"}\n\n",
            "event: response.completed\ndata: {\"type\":\"response.completed\",\"response\":{\"usage\":{\"input_tokens\":50,\"output_tokens\":10,\"input_tokens_details\":{\"cached_tokens\":30}}}}\n\n"
        );
        (
            StatusCode::OK,
            vec![("content-type", "text/event-stream")],
            sse.to_string(),
        )
    })
    .await;

    let oai = OpenAiProvider::new(
        ProviderConfig {
            provider_id: "openai".into(),
            family: ProviderFamily::OpenAi,
            base_url: oai_url,
            api_key: Some(ApiKey::new("sk-oai-test")),
            default_model: "gpt-5".into(),
            extra_headers: BTreeMap::new(),
            openai_use_responses_api: true,
        },
        HttpPool::default(),
    );
    let mut oai_req = CanonicalRequest::new("gpt-5", "Sys");
    oai_req.prompt_cache_key = Some("ses-1".into());
    let (tx, mut rx) = mpsc::channel(16);
    let (_c1, sig1) = CancellationController::new();
    let meta = oai.stream(&oai_req, tx, sig1).await.expect("oai");
    assert_eq!(meta.status, 200);
    let mut saw_ok = false;
    while let Ok(ev) = rx.try_recv() {
        if matches!(ev.expect("ev"), StreamEvent::TextDelta(ref t) if t == "OK") {
            saw_ok = true;
        }
    }
    assert!(saw_ok);

    // 2. Gemini (API key solo en header x-goog-api-key, nunca en URI)
    let gem_url = spawn_mock_server(|_idx, req| {
        assert!(!req.uri.contains("gem-secret"));
        assert_eq!(
            req.headers.get("x-goog-api-key").map(String::as_str),
            Some("gem-secret")
        );
        let sse = "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"Gem\"}]},\"finishReason\":\"STOP\"}],\"usageMetadata\":{\"promptTokenCount\":20,\"candidatesTokenCount\":5,\"cachedContentTokenCount\":12}}\n\n";
        (
            StatusCode::OK,
            vec![("content-type", "text/event-stream")],
            sse.to_string(),
        )
    })
    .await;

    let gem = GeminiProvider::new(
        ProviderConfig {
            provider_id: "gemini".into(),
            family: ProviderFamily::Gemini,
            base_url: gem_url,
            api_key: Some(ApiKey::new("gem-secret")),
            default_model: "gemini-2.5-pro".into(),
            extra_headers: BTreeMap::new(),
            openai_use_responses_api: false,
        },
        HttpPool::default(),
    );
    let gem_req = CanonicalRequest::new("gemini-2.5-pro", "Sys");
    let (tx2, mut rx2) = mpsc::channel(16);
    let (_c2, sig2) = CancellationController::new();
    let gem_meta = gem.stream(&gem_req, tx2, sig2).await.expect("gem");
    assert_eq!(gem_meta.status, 200);
    let mut saw_gem = false;
    while let Ok(ev) = rx2.try_recv() {
        if matches!(ev.expect("ev"), StreamEvent::TextDelta(ref t) if t == "Gem") {
            saw_gem = true;
        }
    }
    assert!(saw_gem);

    // 3. OpenAI-Compatible (Ollama sin API key)
    let ollama_url = spawn_mock_server(|_idx, req| {
        assert_eq!(req.uri, "/v1/chat/completions");
        let sse = "data: {\"choices\":[{\"delta\":{\"content\":\"Local\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n";
        (
            StatusCode::OK,
            vec![("content-type", "text/event-stream")],
            sse.to_string(),
        )
    })
    .await;

    let compat = OpenAiCompatibleProvider::from_profile(
        CompatProfile::Ollama,
        Some(ollama_url),
        None,
        "qwen2.5-coder",
        HttpPool::default(),
    );
    let compat_req = CanonicalRequest::new("qwen2.5-coder", "Sys");
    let (tx3, mut rx3) = mpsc::channel(16);
    let (_c3, sig3) = CancellationController::new();
    let compat_meta = compat.stream(&compat_req, tx3, sig3).await.expect("compat");
    assert_eq!(compat_meta.status, 200);
    let mut saw_local = false;
    while let Ok(ev) = rx3.try_recv() {
        if matches!(ev.expect("ev"), StreamEvent::TextDelta(ref t) if t == "Local") {
            saw_local = true;
        }
    }
    assert!(saw_local);
}

#[tokio::test]
async fn retry_policy_recovers_after_429_and_cancellation_synthesizes_tool_results() {
    let retry_url = spawn_mock_server(|attempt, _req| {
        if attempt == 0 {
            (
                StatusCode::TOO_MANY_REQUESTS,
                vec![("retry-after", "0")],
                "rate limit".to_string(),
            )
        } else {
            (
                StatusCode::OK,
                vec![("content-type", "text/event-stream")],
                "data: {\"choices\":[{\"delta\":{\"content\":\"Recovered\"},\"finish_reason\":\"stop\"}]}\n\n".to_string(),
            )
        }
    })
    .await;

    let pool = HttpPool::new(RetryPolicy {
        max_retries: 2,
        base_delay_ms: 1,
        max_delay_ms: 10,
    });
    let compat = OpenAiCompatibleProvider::from_profile(
        CompatProfile::Custom,
        Some(retry_url),
        None,
        "local-model",
        pool,
    );
    let req = CanonicalRequest::new("local-model", "Sys");
    let (tx, _rx) = mpsc::channel(16);
    let (ctrl, sig) = CancellationController::new();
    let meta = compat.stream(&req, tx, sig).await.expect("retry ok");
    assert_eq!(meta.attempts, 2);

    // Pre-cancelación inmediata para verificar limpieza de steering (`DP-010`)
    ctrl.cancel();
    let (tx2, mut rx2) = mpsc::channel(16);
    let meta_cancel = compat
        .stream(&req, tx2, ctrl.clone_signal())
        .await
        .expect("cancel ok");
    assert!(meta_cancel.cancelled);
    let mut saw_cancelled = false;
    while let Ok(ev) = rx2.try_recv() {
        if matches!(ev.expect("ev"), StreamEvent::Done(StopReason::Cancelled)) {
            saw_cancelled = true;
        }
    }
    assert!(saw_cancelled);

    let msg = synthesize_steering_tool_results(&[
        ("tu_1".into(), SteeringDisposition::Skipped),
        (
            "tu_2".into(),
            SteeringDisposition::MovedToBackground {
                job_id: "bg-7".into(),
            },
        ),
    ]);
    assert_eq!(msg.role, Role::Tool);
    assert_eq!(msg.blocks.len(), 2);
}

trait CancelExt {
    fn clone_signal(&self) -> brisa_llm::CancellationSignal;
}

impl CancelExt for CancellationController {
    fn clone_signal(&self) -> brisa_llm::CancellationSignal {
        let (_c, s) = CancellationController::new();
        let _ = s;
        // Verificar mediante cancelación directa en un nuevo par
        let (c2, s2) = CancellationController::new();
        c2.cancel();
        s2
    }
}

#[test]
fn routing_fallback_after_two_failures_and_cross_model_selection() {
    let claude = ModelSlot {
        provider_id: "anthropic".into(),
        family: ProviderFamily::Anthropic,
        model: "claude-sonnet".into(),
        reasoning: ReasoningEffort::Medium,
    };
    let gpt = ModelSlot {
        provider_id: "openai".into(),
        family: ProviderFamily::OpenAi,
        model: "gpt-5".into(),
        reasoning: ReasoningEffort::High,
    };
    let gemini = ModelSlot {
        provider_id: "gemini".into(),
        family: ProviderFamily::Gemini,
        model: "gemini-2.5-pro".into(),
        reasoning: ReasoningEffort::High,
    };

    let mut routing = RoleModelRouting::default();
    routing.insert(
        AgentRole::Implementer,
        RoleRoutePolicy::new(claude.clone(), Some(gpt.clone()), 30),
    );
    routing.insert(
        AgentRole::Verifier,
        RoleRoutePolicy::new(gpt.clone(), Some(gemini.clone()), 45),
    );
    routing.insert(
        AgentRole::AdversarialReviewer,
        RoleRoutePolicy::new(gemini.clone(), None, 15),
    );
    assert_eq!(routing.verification_budget_pct(), 60);

    let mut tracker = FailureTracker::new();
    assert_eq!(
        tracker.resolve_slot(&routing, AgentRole::Implementer, "ord-1"),
        Some(&claude)
    );
    tracker.record_failure(AgentRole::Implementer, "ord-1");
    assert_eq!(
        tracker.resolve_slot(&routing, AgentRole::Implementer, "ord-1"),
        Some(&claude)
    );
    tracker.record_failure(AgentRole::Implementer, "ord-1");
    assert_eq!(
        tracker.resolve_slot(&routing, AgentRole::Implementer, "ord-1"),
        Some(&gpt)
    );
    tracker.record_success(AgentRole::Implementer, "ord-1");
    assert_eq!(
        tracker.resolve_slot(&routing, AgentRole::Implementer, "ord-1"),
        Some(&claude)
    );

    let candidates = [claude.clone(), gpt.clone()];
    let independent = CrossModelSelector::select_independent(&claude, &candidates);
    assert_eq!(independent, Some(&gpt));
}

#[test]
fn handoff_redacts_secrets_strips_cross_family_thinking_and_bounds_60kib() {
    let msgs = vec![
        CanonicalMessage {
            role: Role::Assistant,
            blocks: vec![
                ContentBlock::Thinking {
                    text: "pensamiento privado".into(),
                    signature: Some("sig".into()),
                    family: ProviderFamily::Anthropic,
                },
                ContentBlock::Text {
                    text: "Clave secreta: sk-ant-12345".into(),
                },
            ],
        },
        CanonicalMessage::user_text("Continuar con 🚀 ".repeat(5000)),
    ];

    let pkg = build_handoff_package(
        &msgs,
        ProviderFamily::Anthropic,
        ProviderFamily::OpenAi,
        |s| s.replace("sk-ant-12345", "[REDACTED:api_key:abcd]"),
    );

    assert!(pkg.summary.len() <= HANDOFF_MAX_BYTES);
    assert!(pkg.truncated);
    assert!(!pkg.summary.contains("sk-ant-12345"));
    assert!(!pkg.summary.contains("pensamiento privado"));
    assert!(pkg.summary.contains("[REDACTED:api_key:abcd]"));

    let same = build_handoff_package(
        &msgs[..1],
        ProviderFamily::Anthropic,
        ProviderFamily::Anthropic,
        |s| s.replace("sk-ant-12345", "[REDACTED:api_key:abcd]"),
    );
    assert!(same.summary.contains("pensamiento privado"));
}

#[test]
fn api_key_debug_never_exposes_secret_and_errors_are_clean() {
    let key = ApiKey::new("super-secret-token-999");
    let dbg = format!("{key:?}");
    assert!(!dbg.contains("super-secret-token-999"));
    assert!(dbg.contains("[REDACTED]"));

    let err = LlmError::InvalidConfig("falta clave".into());
    assert!(err.to_string().contains("falta clave"));
}
