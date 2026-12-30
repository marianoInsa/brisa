use brisa_core::platform::verify_private_permissions;
use brisa_core::security::{ApprovalMode, Redactor, SecurityEngine};
use brisa_core::session::{
    open_and_recover, SessionEvent, SessionIndex, SessionManager, UsageLog, UsageRecord,
};
use brisa_core::tools::{core_tool_specs, ToolContext, ToolExecutor, ToolInvocation};
use serde_json::json;
use std::fs;
use std::path::PathBuf;

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let p = std::env::temp_dir().join(format!(
            "brisa-ts-{prefix}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[tokio::test]
async fn parallel_reads_preserve_deterministic_order_and_redact_outputs() {
    let ws = TempDirGuard::new("tools");
    fs::write(ws.0.join("a.txt"), "alpha\nbeta\n").unwrap();
    fs::write(ws.0.join("b.txt"), "token=sk-ant-api03-secretvalue999999\n").unwrap();
    fs::write(ws.0.join(".env"), "SECRET=123456\n").unwrap();

    let mut redactor = Redactor::from_key([7u8; 32]);
    redactor.register_session_secret("secretvalue999999");
    let sec = SecurityEngine::new(ApprovalMode::Auto, ws.0.clone(), None);
    let exec = ToolExecutor::new(ToolContext::new(sec, redactor));

    assert_eq!(core_tool_specs().len(), 7);
    assert!(core_tool_specs().iter().any(|t| t.name == "run_tests"));
    assert!(core_tool_specs().iter().any(|t| t.name == "update_steps"));

    let batch = vec![
        ToolInvocation {
            id: "t1".into(),
            name: "read_file".into(),
            input: json!({ "path": "a.txt", "start_line": 2, "end_line": 2 }),
        },
        ToolInvocation {
            id: "t2".into(),
            name: "read_file".into(),
            input: json!({ "path": "b.txt" }),
        },
        ToolInvocation {
            id: "t3".into(),
            name: "read_file".into(),
            input: json!({ "path": ".env" }),
        },
        ToolInvocation {
            id: "t4".into(),
            name: "edit_file".into(),
            input: json!({ "path": "a.txt", "old_text": "beta", "new_text": "gamma" }),
        },
    ];

    let res = exec.execute_batch(&batch).await;
    assert_eq!(res.len(), 4);
    assert_eq!(res[0].tool_use_id, "t1");
    assert!(!res[0].is_error);
    assert!(res[0].content.contains("2: beta"));

    assert_eq!(res[1].tool_use_id, "t2");
    assert!(!res[1].is_error);
    assert!(!res[1].content.contains("secretvalue999999"));
    assert!(res[1].content.contains("[REDACTED:"));

    // .env debe exigir confirmación en modo Auto.
    assert_eq!(res[2].tool_use_id, "t3");
    assert!(res[2].is_error);

    assert_eq!(res[3].tool_use_id, "t4");
    assert!(!res[3].is_error);
    assert_eq!(
        fs::read_to_string(ws.0.join("a.txt")).unwrap(),
        "alpha\ngamma\n"
    );
}

#[tokio::test]
async fn edit_file_unified_patch_and_bash_timeout_and_process_cleanup() {
    let ws = TempDirGuard::new("patch");
    fs::write(ws.0.join("lib.rs"), "fn a() {}\nfn b() {}\nfn c() {}\n").unwrap();

    let redactor = Redactor::from_key([9u8; 32]);
    let sec = SecurityEngine::new(ApprovalMode::Auto, ws.0.clone(), None);
    let exec = ToolExecutor::new(ToolContext::new(sec, redactor));

    let patch = "@@ -1,3 +1,3 @@\n fn a() {}\n-fn b() {}\n+fn b_v2() {}\n fn c() {}";
    let res = exec
        .execute_one(&ToolInvocation {
            id: "p1".into(),
            name: "edit_file".into(),
            input: json!({ "path": "lib.rs", "patch": patch }),
        })
        .await;
    assert!(!res.is_error, "{}", res.content);
    assert_eq!(
        fs::read_to_string(ws.0.join("lib.rs")).unwrap(),
        "fn a() {}\nfn b_v2() {}\nfn c() {}\n"
    );

    #[cfg(unix)]
    {
        let timed_out = exec
            .execute_one(&ToolInvocation {
                id: "b1".into(),
                name: "bash".into(),
                input: json!({ "command": "sleep 2", "timeout_ms": 150 }),
            })
            .await;
        assert!(timed_out.is_error);
        assert!(timed_out.content.contains("timeout"));

        let started = exec
            .execute_one(&ToolInvocation {
                id: "pr1".into(),
                name: "process".into(),
                input: json!({ "action": "start", "command": "echo hi-bg && sleep 5" }),
            })
            .await;
        assert!(!started.is_error, "{}", started.content);
        assert!(started.content.contains("job_id=job_1"));

        exec.shutdown().await;
    }
}

#[test]
fn session_append_crash_recovery_fork_handoff_and_usage_jsonl() {
    let ws = TempDirGuard::new("ses-ws");
    let data = TempDirGuard::new("ses-data");

    let redactor = Redactor::load_or_create(&data.0).expect("redactor");
    let mgr = SessionManager::for_workspace(data.0.clone(), &ws.0).expect("mgr");

    let sid = mgr
        .create_session("anthropic", "claude-sonnet", "Prueba", &redactor)
        .expect("create");
    mgr.append_event(
        &sid,
        2,
        &SessionEvent::MessageAppended {
            role: "user".into(),
            content: "usa clave sk-ant-api03-supersecret123456".into(),
        },
        &redactor,
    )
    .expect("append msg");
    mgr.append_event(
        &sid,
        3,
        &SessionEvent::TurnSummary {
            requests: 1,
            input_tokens: 100,
            output_tokens: 50,
            cache_read_tokens: 80,
            cache_write_tokens: 20,
            ttft_ms: 120,
            tool_ms: 15,
            turn_ms: 400,
            estimated_cost_usd: 0.001,
        },
        &redactor,
    )
    .expect("append summary");

    let ses_file = mgr.session_file(&sid).unwrap();
    verify_private_permissions(&ses_file).expect("0600");
    let raw_disk = fs::read_to_string(&ses_file).unwrap();
    assert!(!raw_disk.contains("supersecret123456"));
    assert!(raw_disk.contains("[REDACTED:"));

    // Simular crash con cola truncada al final del archivo.
    use std::io::Write;
    let mut f = fs::OpenOptions::new().append(true).open(&ses_file).unwrap();
    f.write_all(b"{\"schema_version\":1,\"seq\":4,\"truncated")
        .unwrap();
    drop(f);

    let (recs, report, _) = open_and_recover(&ses_file).expect("recover");
    assert_eq!(recs.len(), 3);
    assert!(report.truncated_bytes > 0);

    // Corromper sessions.idx y verificar reconstrucción determinista.
    fs::remove_file(mgr.sessions_dir.join("sessions.idx")).unwrap();
    let idx = SessionIndex::load_or_rebuild(&mgr.sessions_dir).unwrap();
    assert_eq!(idx.sessions.get(&sid).unwrap().turns, 1);

    // Fork y handoff.
    let forked = mgr.fork_session(&sid, &redactor).expect("fork");
    assert_ne!(forked, sid);
    let loaded_fork = mgr.resume_session(&forked).expect("resume fork");
    assert_eq!(loaded_fork.records.len(), 3);

    mgr.append_event(
        &forked,
        4,
        &SessionEvent::HandoffRecorded {
            from_provider: "anthropic".into(),
            to_provider: "openai".into(),
            to_model: "gpt-5".into(),
            sha256: "abc".into(),
            summary: "resumen".into(),
        },
        &redactor,
    )
    .unwrap();
    let listed = mgr.list_sessions().unwrap();
    assert_eq!(listed.len(), 2);

    // UsageLog mensual.
    let usage_path = UsageLog::append(
        &data.0,
        &UsageRecord {
            schema_version: 1,
            ts_unix_ms: 1_798_588_800_000, // 2026-12
            repo_hash: mgr.repo_hash.clone(),
            session_id: sid.clone(),
            provider: "anthropic".into(),
            model: "claude-sonnet".into(),
            input_tokens: 100,
            output_tokens: 50,
            cache_read_tokens: 80,
            cache_write_tokens: 20,
            ttft_ms: 120,
            tool_ms: 15,
            turn_ms: 400,
            interventions: 0,
            active_skills: vec![],
            estimated_cost_usd: 0.001,
        },
    )
    .unwrap();
    assert!(usage_path.ends_with("usage-2026-12.jsonl"));
    verify_private_permissions(&usage_path).expect("usage 0600");
}
