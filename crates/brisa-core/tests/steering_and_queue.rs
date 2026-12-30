use brisa_core::security::{ApprovalMode, Redactor, SecurityEngine};
use brisa_core::tools::{ToolContext, ToolExecutor, ToolInvocation};
use serde_json::json;
use std::fs;
use std::path::PathBuf;
use tokio::sync::watch;

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let p = std::env::temp_dir().join(format!(
            "brisa-steer-{prefix}-{}-{}",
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
async fn pre_steered_batch_skips_all_tools_with_1_to_1_tool_use_ids() {
    let ws = TempDirGuard::new("pre");
    fs::write(ws.0.join("a.txt"), "hola\n").unwrap();

    let sec = SecurityEngine::new(ApprovalMode::Auto, ws.0.clone(), None);
    let exec = ToolExecutor::new(ToolContext::new(sec, Redactor::from_key([1u8; 32])));

    let batch = vec![
        ToolInvocation {
            id: "call_1".into(),
            name: "read_file".into(),
            input: json!({ "path": "a.txt" }),
        },
        ToolInvocation {
            id: "call_2".into(),
            name: "write_file".into(),
            input: json!({ "path": "b.txt", "content": "no debe escribirse" }),
        },
    ];

    let (_tx, mut rx) = watch::channel(true);
    let res = exec.execute_batch_steerable(&batch, &mut rx).await;
    assert_eq!(res.len(), 2);
    assert_eq!(res[0].tool_use_id, "call_1");
    assert_eq!(res[0].content, "[skipped: user steering]");
    assert_eq!(res[1].tool_use_id, "call_2");
    assert_eq!(res[1].content, "[skipped: user steering]");
    assert!(!ws.0.join("b.txt").exists());
}

#[cfg(unix)]
#[tokio::test]
async fn active_bash_moves_to_background_on_steering_and_cleans_up_on_shutdown() {
    let ws = TempDirGuard::new("bg");
    let sec = SecurityEngine::new(ApprovalMode::Auto, ws.0.clone(), None);
    let exec = ToolExecutor::new(ToolContext::new(sec, Redactor::from_key([2u8; 32])));

    let batch = vec![
        ToolInvocation {
            id: "b_long".into(),
            name: "bash".into(),
            input: json!({ "command": "echo started && sleep 5" }),
        },
        ToolInvocation {
            id: "r_after".into(),
            name: "read_file".into(),
            input: json!({ "path": "missing.txt" }),
        },
    ];

    let (tx, mut rx) = watch::channel(false);
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(80)).await;
        let _ = tx.send(true);
    });

    let res = exec.execute_batch_steerable(&batch, &mut rx).await;
    assert_eq!(res.len(), 2);
    assert_eq!(res[0].tool_use_id, "b_long");
    assert!(
        res[0].content.contains("[moved to bg: job_id=job_1]"),
        "actual: {}",
        res[0].content
    );
    assert_eq!(res[1].tool_use_id, "r_after");
    assert_eq!(res[1].content, "[skipped: user steering]");

    let status = exec
        .execute_one(&ToolInvocation {
            id: "st_1".into(),
            name: "process".into(),
            input: json!({ "action": "status", "job_id": "job_1" }),
        })
        .await;
    assert!(!status.is_error);
    assert!(status.content.contains("job_id=job_1"));

    exec.shutdown().await;
}

#[tokio::test]
async fn run_tests_respects_security_engine_and_runner_anti_spoofing() {
    let ws = TempDirGuard::new("rt-sec");
    let sec = SecurityEngine::new(ApprovalMode::Read, ws.0.clone(), None);
    let exec = ToolExecutor::new(ToolContext::new(sec, Redactor::from_key([4u8; 32])));

    let res = exec
        .execute_one(&ToolInvocation {
            id: "rt_1".into(),
            name: "run_tests".into(),
            input: json!({ "runner": "cargo" }),
        })
        .await;
    assert!(res.is_error);
    assert!(res.content.contains("run_tests denegado"));

    assert!(brisa_core::tdd::runner::validate_runner_args(&["-k".into()]).is_err());
    assert!(brisa_core::tdd::runner::validate_runner_args(&["--manifest-path".into()]).is_err());
    assert!(brisa_core::tdd::runner::validate_runner_args(&["-run".into()]).is_err());
}
