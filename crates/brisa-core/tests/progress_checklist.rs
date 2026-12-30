use brisa_core::progress::{
    ProgressChecklist, ProgressEnforcementMode, ProgressStep, SharedProgressTracker,
    SharedProgressWriteGate, StepStatus,
};
use brisa_core::security::{ActionDecision, ApprovalMode, Redactor, SecurityEngine, ToolAction};
use brisa_core::session::{open_and_recover, SessionEvent, SessionManager};
use brisa_core::tools::{ToolContext, ToolExecutor, ToolInvocation};
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let p = std::env::temp_dir().join(format!(
            "brisa-prog-{prefix}-{}-{}",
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

#[test]
fn progress_checklist_invariants_and_pct() {
    let mut chk = ProgressChecklist::new(ProgressEnforcementMode::Strict, 1);
    let err = chk.replace_steps(vec![
        ProgressStep {
            id: "a".into(),
            title: "Paso 1".into(),
            status: StepStatus::InProgress,
            note: None,
        },
        ProgressStep {
            id: "b".into(),
            title: "Paso 2".into(),
            status: StepStatus::InProgress,
            note: None,
        },
    ]);
    assert!(err.is_err());

    let sum = chk
        .replace_steps(vec![
            ProgressStep {
                id: String::new(),
                title: "Analizar".into(),
                status: StepStatus::Done,
                note: None,
            },
            ProgressStep {
                id: String::new(),
                title: "Implementar".into(),
                status: StepStatus::InProgress,
                note: None,
            },
            ProgressStep {
                id: String::new(),
                title: "Omitido".into(),
                status: StepStatus::Skipped,
                note: None,
            },
        ])
        .unwrap();
    assert_eq!(sum.revision, 1);
    assert_eq!(sum.total, 3);
    assert_eq!(sum.done, 1);
    assert_eq!(sum.skipped, 1);
    assert_eq!(sum.progress_pct, 66);
    assert_eq!(sum.active_title.as_deref(), Some("Implementar"));
    assert!(chk.has_active_step());
    assert_eq!(chk.unresolved_count(), 1);
}

#[tokio::test]
async fn strict_progress_gate_blocks_mutations_until_in_progress_declared() {
    let ws = TempDirGuard::new("gate");
    let tracker = SharedProgressTracker::new(ProgressEnforcementMode::Strict, 1);
    let mut sec = SecurityEngine::new(ApprovalMode::Auto, ws.0.clone(), None);
    sec.add_write_gate(Arc::new(SharedProgressWriteGate::new(tracker.clone())));

    // Bloquea write_file y shell mutante sin paso in_progress.
    assert!(matches!(
        sec.evaluate(&ToolAction::WriteFile {
            path: Path::new("src/main.rs"),
            new_content: "fn main() {}",
        }),
        ActionDecision::Deny { .. }
    ));
    assert!(matches!(
        sec.evaluate(&ToolAction::ShellCommand {
            command: "rm\tsrc/main.rs",
        }),
        ActionDecision::Deny { .. }
    ));
    assert!(matches!(
        sec.evaluate(&ToolAction::ShellCommand {
            command: "echo $(rm -rf src)",
        }),
        ActionDecision::Deny { .. }
    ));
    assert!(matches!(
        sec.evaluate(&ToolAction::ShellCommand {
            command: "git -C repo commit -m test",
        }),
        ActionDecision::Deny { .. }
    ));
    assert!(matches!(
        sec.evaluate(&ToolAction::ShellCommand {
            command: "env rm src/main.rs",
        }),
        ActionDecision::Deny { .. }
    ));
    // Permite comandos de solo lectura/test.
    assert!(matches!(
        sec.evaluate(&ToolAction::ShellCommand {
            command: "cargo test --quiet",
        }),
        ActionDecision::Allow
    ));

    // Declarar paso in_progress mediante la tool update_steps desbloquea mutaciones.
    let exec = ToolExecutor::new(
        ToolContext::new(sec.clone(), Redactor::from_key([7u8; 32])).with_progress(tracker),
    );
    let res = exec
        .execute_one(&ToolInvocation {
            id: "u1".into(),
            name: "update_steps".into(),
            input: json!({
                "steps": [
                    { "title": "Escribir modulo", "status": "in_progress" },
                    { "title": "Verificar", "status": "pending" }
                ]
            }),
        })
        .await;
    assert!(!res.is_error, "{}", res.content);
    assert!(res.content.contains("0/2 (0%)"));

    assert!(matches!(
        sec.evaluate(&ToolAction::WriteFile {
            path: Path::new("src/main.rs"),
            new_content: "fn main() {}",
        }),
        ActionDecision::Allow
    ));
}

#[test]
fn session_persists_steps_updated_with_redaction_and_recovery() {
    let ws = TempDirGuard::new("ses-ws");
    let data = TempDirGuard::new("ses-data");
    let mut redactor = Redactor::load_or_create(&data.0).unwrap();
    redactor.register_session_secret("my-super-secret-value-123");
    let mgr = SessionManager::for_workspace(data.0.clone(), &ws.0).unwrap();
    let sid = mgr
        .create_session("anthropic", "claude-sonnet", "Progreso", &redactor)
        .unwrap();

    mgr.append_event(
        &sid,
        2,
        &SessionEvent::StepsUpdated {
            flow_id: None,
            revision: 1,
            progress_pct: 50,
            steps: vec![ProgressStep {
                id: "s1".into(),
                title: "Usar my-super-secret-value-123".into(),
                status: StepStatus::Done,
                note: None,
            }],
        },
        &redactor,
    )
    .unwrap();

    let path = mgr.session_file(&sid).unwrap();
    let raw = fs::read_to_string(&path).unwrap();
    assert!(!raw.contains("my-super-secret-value-123"));
    let (recs, _, _) = open_and_recover(&path).unwrap();
    assert_eq!(recs.len(), 2);
}
