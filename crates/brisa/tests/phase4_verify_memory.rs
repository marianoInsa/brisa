use brisa::copilot_runtime::{CopilotConfig, CopilotController};
use brisa_core::platform::canonical_repo_hash;
use brisa_core::security::{ApprovalMode, Redactor};
use brisa_core::session::now_unix_ms;
use brisa_learn::{
    compute_snapshot, verify_skill_pin, EvidenceRef, FrictionSignal, SignalKind, SignatureKey,
    SkillDraft, SkillScope, DAY_MS,
};
use brisa_llm::{
    BoxFuture, CanonicalRequest, LlmError, LlmProvider, ProviderFamily, ProviderTurnMeta,
    StopReason, StreamEvent,
};
use brisa_tui::{CoreEvent, UiAction};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::mpsc;

const SECRET: &str = "sk-test-1234567890ABCDEF";

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "brisa-phase4-{prefix}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        brisa_core::platform::ensure_private_dir(&path).expect("temp dir");
        Self(path)
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct OkProvider;

impl LlmProvider for OkProvider {
    fn provider_id(&self) -> &str {
        "mock"
    }

    fn family(&self) -> ProviderFamily {
        ProviderFamily::Anthropic
    }

    fn build_request_body(&self, _req: &CanonicalRequest) -> Result<String, LlmError> {
        Ok("{}".into())
    }

    fn stream<'a>(
        &'a self,
        _req: &'a CanonicalRequest,
        tx: mpsc::Sender<Result<StreamEvent, LlmError>>,
        cancel: brisa_llm::CancellationSignal,
    ) -> BoxFuture<'a, Result<ProviderTurnMeta, LlmError>> {
        Box::pin(async move {
            if !cancel.is_cancelled() {
                let _ = tx.send(Ok(StreamEvent::TextDelta("ok".into()))).await;
                let _ = tx.send(Ok(StreamEvent::Done(StopReason::EndTurn))).await;
            }
            Ok(ProviderTurnMeta {
                status: 200,
                prefix_hash: "mock".into(),
                quota: None,
                attempts: 1,
                cancelled: cancel.is_cancelled(),
            })
        })
    }
}

fn make_controller(
    ws: &TempDirGuard,
    data: &TempDirGuard,
    core_tx: mpsc::Sender<CoreEvent>,
) -> CopilotController {
    CopilotController::new(
        CopilotConfig {
            workspace_root: ws.0.clone(),
            brisa_data_dir: data.0.clone(),
            approval_mode: ApprovalMode::Auto,
            family: ProviderFamily::Anthropic,
            model: "claude-sonnet-4-5".into(),
            max_turns: 4,
            tdd_enabled: false,
            tdd_review_red: false,
        },
        Box::new(OkProvider),
        Redactor::from_key([11u8; 32]),
        core_tx,
    )
    .expect("controller")
}

fn drain_notices(rx: &mut mpsc::Receiver<CoreEvent>) -> String {
    let mut out = String::new();
    while let Ok(ev) = rx.try_recv() {
        if let CoreEvent::StatusNotice { message } = ev {
            out.push_str(&message);
            out.push('\n');
        }
    }
    out
}

fn extract_token(text: &str) -> String {
    text.lines()
        .filter_map(|line| line.split("token=").nth(1))
        .filter_map(|rest| rest.split_whitespace().next())
        .map(|token| {
            token
                .trim_matches(|c: char| !c.is_ascii_hexdigit())
                .to_string()
        })
        .find(|token| !token.is_empty())
        .unwrap_or_default()
}

async fn pin_verify(
    ctrl: &mut CopilotController,
    core_rx: &mut mpsc::Receiver<CoreEvent>,
    id: &str,
) {
    assert!(ctrl
        .handle_slash_command(&format!("/verify pin {id}"))
        .await
        .unwrap());
    let preview = drain_notices(core_rx);
    let token = extract_token(&preview);
    assert!(!token.is_empty(), "{preview}");
    assert!(ctrl
        .handle_slash_command(&format!("/verify pin {id} confirm {token}"))
        .await
        .unwrap());
}

const VERIFY_FEATURE_MD: &str = r#"# Demo
## Sub-features
- Flujo de demostración.
## Ruta de usuario
- Abre `/demo` y usa `src/app.rs`.
## Comandos de driver
- `curl http://127.0.0.1:8080/health`
- `wait-settle logged_in`
- `assert cookie persisted`
## Gotchas / qué suele mentir
- El endpoint responde OK antes de persistir.
"#;

fn write_verify_fixture(workspace: &Path, id: &str, doctor: &str) -> PathBuf {
    let skill_dir = workspace.join(".agents").join("skills").join(id);
    let features_dir = skill_dir.join("references").join("features");
    fs::create_dir_all(&features_dir).unwrap();
    fs::create_dir_all(workspace.join("src")).unwrap();
    fs::write(workspace.join("src").join("app.rs"), "fn main() {}\n").unwrap();
    let skill_md = format!(
        "---\nname: {id}\ndescription: \"Verificacion demo\"\nmetadata:\n  brisa:\n    schema: 1\n    approved_at: 1700000000000\n    priority: high\n    triggers:\n      - verify\n      - demo\n    evidence:\n      - \"session=s1 seq=1 ts=1700000000000\"\n    doctor: \"{doctor}\"\n---\n# {id}\n## Regla\nEjecuta doctor antes de verificar y usa esperas por estado observable.\n"
    );
    fs::write(skill_dir.join("SKILL.md"), skill_md).unwrap();
    fs::write(
        features_dir.join("README.md"),
        "# Mapa de features\n1. `login.md`\n",
    )
    .unwrap();
    fs::write(features_dir.join("login.md"), VERIFY_FEATURE_MD).unwrap();
    fs::write(
        skill_dir
            .join("references")
            .join("multi-surface-journeys.md"),
        "# Journeys\n- Web y CLI comparten sesion.\n",
    )
    .unwrap();
    skill_dir
}

fn write_raw_session(path: &Path, ts: u64, user_text: &str) {
    let jsonl = format!(
        "{{\"schema_version\":1,\"seq\":1,\"ts_unix_ms\":{},\"event\":{{\"type\":\"message_appended\",\"role\":\"assistant\",\"content\":\"listo\"}}}}\n{{\"schema_version\":1,\"seq\":2,\"ts_unix_ms\":{},\"event\":{{\"type\":\"message_appended\",\"role\":\"user\",\"content\":\"{}\"}}}}\n",
        ts,
        ts + 1,
        user_text.replace('"', "\\\"")
    );
    fs::write(path, jsonl).unwrap();
}

fn snapshot_files(root: &Path) -> Vec<String> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
        let mut entries: Vec<PathBuf> = fs::read_dir(dir)
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .collect();
        entries.sort();
        for path in entries {
            let rel = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            if path.is_dir() {
                out.push(format!("{rel}/"));
                walk(root, &path, out);
            } else {
                out.push(format!("{rel}:{}", fs::read(&path).unwrap().len()));
            }
        }
    }
    let mut out = Vec::new();
    walk(root, root, &mut out);
    out
}

#[tokio::test]
async fn verify_slash_list_maintain_doctor_pin_and_redaction() {
    let ws = TempDirGuard::new("ws-verify");
    let data = TempDirGuard::new("data-verify");
    let skill_dir = write_verify_fixture(&ws.0, "verify-demo", &format!("printf {SECRET}"));
    let broken_dir = ws.0.join(".agents").join("skills").join("verify-broken");
    fs::create_dir_all(&broken_dir).unwrap();
    fs::write(broken_dir.join("SKILL.md"), "contenido invalido\n").unwrap();

    let (core_tx, mut core_rx) = mpsc::channel::<CoreEvent>(512);
    let mut ctrl = make_controller(&ws, &data, core_tx);

    assert!(ctrl.handle_slash_command("/verify list").await.unwrap());
    let notices = drain_notices(&mut core_rx);
    assert!(notices.contains("verify-demo"), "{notices}");
    assert!(notices.contains("pin=sin pin"), "{notices}");
    assert!(notices.contains("features=1"), "{notices}");
    assert!(notices.contains("verify-broken"), "{notices}");
    assert!(notices.contains("error="), "{notices}");

    assert!(ctrl.handle_slash_command("/verify maintain").await.unwrap());
    let notices = drain_notices(&mut core_rx);
    assert!(notices.contains("verify-demo: ok"), "{notices}");

    fs::remove_file(ws.0.join("src").join("app.rs")).unwrap();
    assert!(ctrl
        .handle_slash_command("/verify maintain verify-demo")
        .await
        .unwrap());
    let notices = drain_notices(&mut core_rx);
    assert!(notices.contains("verify-demo: drift"), "{notices}");
    assert!(notices.contains("missing_paths: src/app.rs"), "{notices}");
    assert!(notices.contains("obsolete_features: login.md"), "{notices}");

    // Sin pin no se ejecuta doctor.
    assert!(ctrl
        .handle_slash_command("/verify doctor verify-demo")
        .await
        .unwrap());
    let notices = drain_notices(&mut core_rx);
    assert!(notices.contains("sin pin"), "{notices}");
    assert!(!notices.contains("exit_code=0"), "{notices}");

    pin_verify(&mut ctrl, &mut core_rx, "verify-demo").await;
    let notices = drain_notices(&mut core_rx);
    assert!(
        notices.contains("Pin verificado para verify-demo:"),
        "{notices}"
    );
    assert!(verify_skill_pin(&ctrl.skill_store, &skill_dir).unwrap());

    assert!(ctrl.handle_slash_command("/verify list").await.unwrap());
    let notices = drain_notices(&mut core_rx);
    assert!(
        notices.contains("verify-demo  pin=verificado  features=1"),
        "{notices}"
    );

    assert!(ctrl
        .handle_slash_command("/verify doctor verify-demo")
        .await
        .unwrap());
    let notices = drain_notices(&mut core_rx);
    assert!(notices.contains("exit_code=0"), "{notices}");
    assert!(notices.contains("success=true"), "{notices}");
    assert!(notices.contains("[REDACTED:"), "{notices}");
    assert!(!notices.contains(SECRET), "{notices}");

    // Cambiar el árbol invalida el pin y la etiqueta no duplica el prefijo.
    fs::write(
        skill_dir
            .join("references")
            .join("multi-surface-journeys.md"),
        "# Journeys\n- Web y CLI comparten sesion.\n- cambio posterior\n",
    )
    .unwrap();
    assert!(ctrl.handle_slash_command("/verify list").await.unwrap());
    let notices = drain_notices(&mut core_rx);
    assert!(
        notices.contains("verify-demo  pin=desactualizado  features=1"),
        "{notices}"
    );
    assert!(!notices.contains("pin=pin"), "{notices}");

    // Usos inválidos responden con aviso, sin pánico.
    assert!(ctrl.handle_slash_command("/verify").await.unwrap());
    assert!(ctrl.handle_slash_command("/verify nope").await.unwrap());
    assert!(ctrl.handle_slash_command("/verify doctor").await.unwrap());
    assert!(ctrl.handle_slash_command("/verify pin").await.unwrap());
    let notices = drain_notices(&mut core_rx);
    assert!(notices.contains("uso: /verify"), "{notices}");
    assert!(notices.contains("desconocido 'nope'"), "{notices}");
}

#[tokio::test]
async fn memory_slash_reflect_ruminate_meditate_redacts_and_reports() {
    let ws = TempDirGuard::new("ws-memory-slash");
    let data = TempDirGuard::new("data-memory-slash");
    let (core_tx, mut core_rx) = mpsc::channel::<CoreEvent>(512);
    let mut ctrl = make_controller(&ws, &data, core_tx);

    // Fixture de sesión con secreto para /ruminate.
    let session_path = ctrl.session_mgr.sessions_dir.join("fixture-secret.jsonl");
    write_raw_session(
        &session_path,
        now_unix_ms().saturating_sub(5_000),
        &format!("En realidad no es así, corrige el puerto con {SECRET}"),
    );
    assert!(ctrl.handle_slash_command("/ruminate").await.unwrap());
    let notices = drain_notices(&mut core_rx);
    assert!(notices.contains("Ruminate:"), "{notices}");
    assert!(notices.contains("nota(s) actualizada(s)"), "{notices}");
    assert!(!notices.contains(SECRET), "{notices}");
    let persisted = fs::read_to_string(ctrl.memory_store.path()).unwrap();
    assert!(!persisted.contains(SECRET), "{persisted}");
    assert!(persisted.contains("[REDACTED:"), "{persisted}");
    assert!(!ctrl.memory_store.notes().is_empty());

    assert!(ctrl
        .handle_slash_command(&format!("/reflect En realidad no es así usa {SECRET}"))
        .await
        .unwrap());
    let notices = drain_notices(&mut core_rx);
    assert!(notices.contains("Reflect:"), "{notices}");
    assert!(!notices.contains(SECRET), "{notices}");
    let persisted = fs::read_to_string(ctrl.memory_store.path()).unwrap();
    assert!(!persisted.contains(SECRET), "{persisted}");

    // Activa una skill que contradice una nota y siembra notas vieja/recurrente.
    let now = now_unix_ms();
    let draft = SkillDraft {
        id: "skill-contra".into(),
        name: "skill-contra".into(),
        description: "Regla contradictoria".into(),
        problem_summary: "Prueba".into(),
        proposed_rule: "Usa unwrap en producción".into(),
        triggers: vec!["unwrap".into()],
        evidence: vec![EvidenceRef {
            session_id: "s1".into(),
            seq: 1,
            ts_unix_ms: now,
            kind: SignalKind::ExplicitCorrectionHighSignal,
            excerpt: "corrige".into(),
        }],
        conflicts_with: Vec::new(),
        created_at_ms: now,
    };
    ctrl.skill_store
        .approve_draft(&draft, SkillScope::Project, now)
        .unwrap();
    ctrl.refresh_active_skills().unwrap();

    let mk_signal = |session: &str, seq: u64, ts: u64, text: &str| FrictionSignal {
        kind: SignalKind::ExplicitCorrectionHighSignal,
        session_id: session.into(),
        seq,
        ts_unix_ms: ts,
        excerpt: text.into(),
        signature: SignatureKey::from_text(text),
        high_signal: true,
    };
    let old_text = format!("Nota vieja sobre estilos de borde {SECRET}");
    let recurrent = "Siempre valida entradas vacías";
    let contradictory = "No uses unwrap en producción";
    ctrl.memory_store
        .reflect(
            &[
                mk_signal("old", 1, now - 70 * DAY_MS, &old_text),
                mk_signal("r1", 1, now - 3_000, recurrent),
                mk_signal("r2", 1, now - 2_000, recurrent),
                mk_signal("r3", 1, now - 1_000, recurrent),
                mk_signal("c1", 1, now - 500, contradictory),
            ],
            now,
            &ctrl.redactor,
        )
        .unwrap();
    let old_id = ctrl
        .memory_store
        .notes()
        .iter()
        .find(|note| note.text.contains("Nota vieja"))
        .unwrap()
        .id
        .clone();
    let recurrent_id = ctrl
        .memory_store
        .notes()
        .iter()
        .find(|note| note.text.contains("Siempre valida"))
        .unwrap()
        .id
        .clone();
    let contradictory_id = ctrl
        .memory_store
        .notes()
        .iter()
        .find(|note| note.text.contains("No uses unwrap"))
        .unwrap()
        .id
        .clone();
    let persisted = fs::read_to_string(ctrl.memory_store.path()).unwrap();
    assert!(!persisted.contains(SECRET), "{persisted}");
    assert!(persisted.contains("[REDACTED:"), "{persisted}");

    assert!(ctrl.handle_slash_command("/meditate").await.unwrap());
    let notices = drain_notices(&mut core_rx);
    assert!(notices.contains("Meditacion:"), "{notices}");
    assert!(notices.contains("restantes="), "{notices}");
    assert!(notices.contains(&format!("podada: {old_id}")), "{notices}");
    assert!(
        notices.contains(&format!("promovida: {recurrent_id}"))
            || notices.contains(&format!("promocion_pendiente: {recurrent_id}")),
        "{notices}"
    );
    assert!(notices.contains("contradiccion:"), "{notices}");
    assert!(notices.contains(&contradictory_id), "{notices}");
    assert!(notices.contains("skill-contra"), "{notices}");
    assert!(!notices.contains(SECRET), "{notices}");
    assert!(ctrl.memory_store.note(&old_id).is_none());
    {
        let note = ctrl.memory_store.note(&recurrent_id).unwrap();
        assert!(note.promoted || note.promotion_pending);
    }

    assert!(ctrl.handle_slash_command("/reflect").await.unwrap());
    assert!(ctrl.handle_slash_command("/ruminate extra").await.unwrap());
    assert!(ctrl.handle_slash_command("/meditate extra").await.unwrap());
    let notices = drain_notices(&mut core_rx);
    assert!(notices.contains("uso: /reflect"), "{notices}");
    assert!(notices.contains("uso: /ruminate"), "{notices}");
    assert!(notices.contains("uso: /meditate"), "{notices}");
}

#[tokio::test]
async fn ratchet_slash_propose_list_approve_reject_never_modifies_repo() {
    let ws = TempDirGuard::new("ws-ratchet");
    let data = TempDirGuard::new("data-ratchet");
    fs::create_dir_all(ws.0.join("src")).unwrap();
    fs::write(
        ws.0.join("src").join("demo.rs"),
        "fn a() { legacy_call(); }\nfn b() { legacy_call(); }\n",
    )
    .unwrap();
    let before = snapshot_files(&ws.0);
    let (core_tx, mut core_rx) = mpsc::channel::<CoreEvent>(512);
    let mut ctrl = make_controller(&ws, &data, core_tx);

    assert!(ctrl
        .handle_slash_command("/ratchet propose legacy_call :: No uses legacy_call")
        .await
        .unwrap());
    let notices = drain_notices(&mut core_rx);
    assert!(notices.contains("CleanupOrder"), "{notices}");
    assert!(notices.contains("DeterministicRule"), "{notices}");
    assert!(notices.contains("legacy_call"), "{notices}");
    assert_eq!(ctrl.ratchet.proposals().len(), 2);
    assert_eq!(snapshot_files(&ws.0), before);

    let ids: Vec<String> = ctrl
        .ratchet
        .proposals()
        .iter()
        .map(|proposal| proposal.id.clone())
        .collect();
    let cleanup_id = ids
        .iter()
        .find(|id| id.contains("cleanup"))
        .unwrap()
        .clone();
    let rule_id = ids.iter().find(|id| id.contains("rule")).unwrap().clone();

    assert!(ctrl.handle_slash_command("/ratchet list").await.unwrap());
    let notices = drain_notices(&mut core_rx);
    assert!(notices.contains(&cleanup_id), "{notices}");
    assert!(notices.contains(&rule_id), "{notices}");
    assert!(notices.contains("estado=Pending"), "{notices}");

    assert!(ctrl
        .handle_slash_command(&format!("/ratchet approve {cleanup_id}"))
        .await
        .unwrap());
    let notices = drain_notices(&mut core_rx);
    assert!(notices.contains("aprobada"), "{notices}");
    assert!(notices.contains("sin cambios aplicados"), "{notices}");
    assert!(notices.contains("cleanup:"), "{notices}");
    assert_eq!(ctrl.ratchet.decisions().len(), 1);
    assert_eq!(snapshot_files(&ws.0), before);

    assert!(ctrl
        .handle_slash_command(&format!("/ratchet reject {rule_id}"))
        .await
        .unwrap());
    let notices = drain_notices(&mut core_rx);
    assert!(notices.contains("rechazada"), "{notices}");
    assert_eq!(ctrl.ratchet.decisions().len(), 2);
    assert_eq!(snapshot_files(&ws.0), before);

    assert!(ctrl
        .handle_slash_command("/ratchet propose otro_patron :: Regla narrativa --non-mechanizable")
        .await
        .unwrap());
    let notices = drain_notices(&mut core_rx);
    assert!(notices.contains("SkillDraft"), "{notices}");
    assert!(notices.contains("Regla narrativa"), "{notices}");
    assert_eq!(snapshot_files(&ws.0), before);

    assert!(ctrl
        .handle_slash_command("/ratchet approve ratchet-missing")
        .await
        .unwrap());
    let notices = drain_notices(&mut core_rx);
    assert!(notices.contains("error /ratchet approve"), "{notices}");

    assert!(ctrl.handle_slash_command("/ratchet").await.unwrap());
    assert!(ctrl
        .handle_slash_command("/ratchet propose solo-firma")
        .await
        .unwrap());
    assert!(ctrl.handle_slash_command("/ratchet nope").await.unwrap());
    let notices = drain_notices(&mut core_rx);
    assert!(notices.contains("uso: /ratchet"), "{notices}");
    assert!(notices.contains("desconocido 'nope'"), "{notices}");
}

#[tokio::test]
async fn ratchet_persists_across_controller_restart_and_not_in_repo() {
    let ws = TempDirGuard::new("ws-ratchet-persist");
    let data = TempDirGuard::new("data-ratchet-persist");
    fs::create_dir_all(ws.0.join("src")).unwrap();
    fs::write(
        ws.0.join("src").join("demo.rs"),
        "fn a() { persist_call(); }\nfn b() { persist_call(); }\n",
    )
    .unwrap();
    let before = snapshot_files(&ws.0);

    let (core_tx, mut core_rx) = mpsc::channel::<CoreEvent>(256);
    let mut ctrl = make_controller(&ws, &data, core_tx);
    assert!(ctrl
        .handle_slash_command("/ratchet propose persist_call :: No uses persist_call")
        .await
        .unwrap());
    let _ = drain_notices(&mut core_rx);
    let ids: Vec<String> = ctrl
        .ratchet
        .proposals()
        .iter()
        .map(|proposal| proposal.id.clone())
        .collect();
    assert_eq!(ids.len(), 2);
    let state_path = ctrl.ratchet.state_path().expect("state path");
    assert!(state_path.starts_with(&data.0), "{state_path:?}");
    assert!(state_path.exists(), "{state_path:?}");
    let persisted = fs::read_to_string(&state_path).unwrap();
    for id in &ids {
        assert!(persisted.contains(id), "{persisted}");
    }
    assert_eq!(snapshot_files(&ws.0), before);
    assert!(!ws.0.join("ratchet-state.json").exists());
    drop(ctrl);

    let (core_tx, mut core_rx) = mpsc::channel::<CoreEvent>(256);
    let mut ctrl = make_controller(&ws, &data, core_tx);
    assert_eq!(ctrl.ratchet.proposals().len(), 2);
    assert!(ctrl.handle_slash_command("/ratchet list").await.unwrap());
    let notices = drain_notices(&mut core_rx);
    for id in &ids {
        assert!(notices.contains(id), "{notices}");
    }
    assert!(notices.contains("estado=Pending"), "{notices}");
    assert!(ctrl
        .handle_slash_command(&format!("/ratchet approve {}", ids[0]))
        .await
        .unwrap());
    let notices = drain_notices(&mut core_rx);
    assert!(notices.contains("aprobada"), "{notices}");
    assert_eq!(ctrl.ratchet.decisions().len(), 1);
    drop(ctrl);

    let (core_tx, mut core_rx) = mpsc::channel::<CoreEvent>(256);
    let mut ctrl = make_controller(&ws, &data, core_tx);
    assert_eq!(ctrl.ratchet.decisions().len(), 1);
    assert!(ctrl
        .handle_slash_command(&format!("/ratchet reject {}", ids[1]))
        .await
        .unwrap());
    let notices = drain_notices(&mut core_rx);
    assert!(notices.contains("rechazada"), "{notices}");
    assert_eq!(ctrl.ratchet.decisions().len(), 2);
    assert_eq!(snapshot_files(&ws.0), before);
}

#[tokio::test]
async fn correction_and_mid_session_activation_update_skill_metrics_once() {
    let ws = TempDirGuard::new("ws-metrics");
    let data = TempDirGuard::new("data-metrics");
    let (core_tx, mut core_rx) = mpsc::channel::<CoreEvent>(512);
    let mut ctrl = make_controller(&ws, &data, core_tx);

    let now = now_unix_ms();
    let text = "Corrige: no uses unwrap en producción";
    let signature = SignatureKey::from_text(text);
    let make = |session: &str| FrictionSignal {
        kind: SignalKind::ExplicitCorrectionHighSignal,
        session_id: session.into(),
        seq: 1,
        ts_unix_ms: now,
        excerpt: text.into(),
        signature: signature.clone(),
        high_signal: true,
    };
    let created = ctrl
        .learn_monitor
        .observe(&[make("metric-a"), make("metric-b")], now)
        .unwrap();
    assert_eq!(created.len(), 1);
    let skill_id = created[0].id.clone();

    assert!(ctrl
        .handle_slash_command(&format!("/skill approve {skill_id} project"))
        .await
        .unwrap());
    let _ = drain_notices(&mut core_rx);
    {
        let counters = ctrl.skill_metrics.counters(&skill_id).expect("counters");
        assert_eq!(counters.invocations, 1);
        assert_eq!(counters.sessions_used, 1);
        assert_eq!(counters.recorrections, 0);
    }
    assert_eq!(ctrl.session_skills_applied.len(), 1);
    let before = compute_snapshot(&ctrl.skill_metrics, &ctrl.learn_monitor)
        .unwrap()
        .skill_effectiveness_pct;
    assert_eq!(before, 100.0);

    // Refresh repetido no vuelve a contar la misma skill en la sesión.
    ctrl.refresh_active_skills().unwrap();
    {
        let counters = ctrl.skill_metrics.counters(&skill_id).expect("counters");
        assert_eq!(counters.invocations, 1);
        assert_eq!(counters.sessions_used, 1);
    }

    // Nueva sesión sobre el mismo workspace: las activas se cuentan una vez al iniciar.
    let (core_tx2, mut core_rx2) = mpsc::channel::<CoreEvent>(512);
    let mut ctrl2 = make_controller(&ws, &data, core_tx2);
    {
        let counters = ctrl2.skill_metrics.counters(&skill_id).expect("counters");
        assert_eq!(counters.invocations, 2);
        assert_eq!(counters.sessions_used, 2);
    }
    ctrl2.refresh_active_skills().unwrap();
    {
        let counters = ctrl2.skill_metrics.counters(&skill_id).expect("counters");
        assert_eq!(counters.invocations, 2);
        assert_eq!(counters.sessions_used, 2);
    }

    let (_ui_tx, mut ui_rx) = mpsc::channel::<UiAction>(8);
    ctrl2
        .run_next_prompt(
            "En realidad no es así, corrige el puerto".into(),
            &mut ui_rx,
        )
        .await
        .unwrap();
    let counters = ctrl2.skill_metrics.counters(&skill_id).expect("counters");
    assert_eq!(counters.invocations, 2);
    assert_eq!(counters.sessions_used, 2);
    assert_eq!(counters.recorrections, 1);
    assert_eq!(ctrl2.skill_metrics.aggregates().corrections_total, 1);
    let after = compute_snapshot(&ctrl2.skill_metrics, &ctrl2.learn_monitor)
        .unwrap()
        .skill_effectiveness_pct;
    assert!(after < before, "before={before} after={after}");
    let _ = drain_notices(&mut core_rx2);
}

fn run_cli(ws: &Path, xdg: &Path, home: &Path, args: &[&str]) -> std::process::Output {
    ProcessCommand::new(env!("CARGO_BIN_EXE_brisa"))
        .current_dir(ws)
        .env("XDG_DATA_HOME", xdg)
        .env("LOCALAPPDATA", xdg)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .args(args)
        .output()
        .expect("run brisa")
}

#[test]
fn cli_verify_and_memory_subcommands_work_and_redact() {
    let ws_guard = TempDirGuard::new("cli-ws");
    let xdg_guard = TempDirGuard::new("cli-xdg");
    let home_guard = TempDirGuard::new("cli-home");
    let ws = ws_guard.0.clone();
    let xdg = xdg_guard.0.clone();
    let home = home_guard.0.clone();
    fs::create_dir_all(&ws).unwrap();
    fs::create_dir_all(&xdg).unwrap();
    fs::create_dir_all(&home).unwrap();
    write_verify_fixture(&ws, "verify-demo", &format!("printf {SECRET}"));

    let list = run_cli(&ws, &xdg, &home, &["verify", "list"]);
    assert!(list.status.success(), "{list:?}");
    let out = String::from_utf8_lossy(&list.stdout);
    assert!(out.contains("verify-demo"), "{out}");
    assert!(out.contains("sin pin"), "{out}");
    assert!(out.contains("features=1"), "{out}");

    let pin_preview = run_cli(&ws, &xdg, &home, &["verify", "pin", "verify-demo"]);
    assert!(pin_preview.status.success(), "{pin_preview:?}");
    let pin_token = extract_token(&String::from_utf8_lossy(&pin_preview.stdout));
    assert!(!pin_token.is_empty(), "{pin_preview:?}");
    let pin = run_cli(
        &ws,
        &xdg,
        &home,
        &["verify", "pin", "verify-demo", "--confirm", &pin_token],
    );
    assert!(pin.status.success(), "{pin:?}");
    assert!(String::from_utf8_lossy(&pin.stdout).contains("Pin verificado"));

    let list = run_cli(&ws, &xdg, &home, &["verify", "list"]);
    assert!(String::from_utf8_lossy(&list.stdout).contains("pin=verificado"));

    let maintain = run_cli(&ws, &xdg, &home, &["verify", "maintain", "verify-demo"]);
    assert!(maintain.status.success(), "{maintain:?}");
    assert!(String::from_utf8_lossy(&maintain.stdout).contains("verify-demo: ok"));

    fs::remove_file(ws.join("src").join("app.rs")).unwrap();
    let maintain = run_cli(&ws, &xdg, &home, &["verify", "maintain"]);
    assert!(maintain.status.success(), "{maintain:?}");
    let out = String::from_utf8_lossy(&maintain.stdout);
    assert!(out.contains("verify-demo: drift"), "{out}");
    assert!(out.contains("missing_paths: src/app.rs"), "{out}");

    let doctor = run_cli(&ws, &xdg, &home, &["verify", "doctor", "verify-demo"]);
    assert!(doctor.status.success(), "{doctor:?}");
    let out = String::from_utf8_lossy(&doctor.stdout);
    assert!(out.contains("exit_code=0"), "{out}");
    assert!(out.contains("[REDACTED:"), "{out}");
    assert!(!out.contains(SECRET), "{out}");

    let data_dir = xdg.join("brisa");
    brisa_core::platform::ensure_private_dir(&data_dir).unwrap();
    let repo_hash = canonical_repo_hash(&ws).unwrap();
    let project_dir = data_dir.join("projects").join(&repo_hash);
    brisa_core::platform::ensure_private_dir(&data_dir.join("projects")).unwrap();
    brisa_core::platform::ensure_private_dir(&project_dir).unwrap();
    let sessions_dir = project_dir.join("sessions");
    brisa_core::platform::ensure_private_dir(&sessions_dir).unwrap();
    write_raw_session(
        &sessions_dir.join("cli-secret.jsonl"),
        now_unix_ms().saturating_sub(5_000),
        &format!("En realidad no es así, corrige el puerto con {SECRET}"),
    );

    let status = run_cli(&ws, &xdg, &home, &["memory", "status"]);
    assert!(status.status.success(), "{status:?}");
    assert!(String::from_utf8_lossy(&status.stdout).contains("Memoria: notas=0"));

    let ruminate = run_cli(&ws, &xdg, &home, &["memory", "ruminate"]);
    assert!(ruminate.status.success(), "{ruminate:?}");
    let out = String::from_utf8_lossy(&ruminate.stdout);
    assert!(out.contains("Ruminate:"), "{out}");
    assert!(out.contains("nota(s) actualizada(s)"), "{out}");
    assert!(!out.contains(SECRET), "{out}");

    let status = run_cli(&ws, &xdg, &home, &["memory", "status"]);
    assert!(status.status.success(), "{status:?}");
    let out = String::from_utf8_lossy(&status.stdout);
    assert!(out.contains("Memoria: notas="), "{out}");
    assert!(out.contains("[REDACTED:"), "{out}");
    assert!(!out.contains(SECRET), "{out}");

    let notes_path = data_dir
        .join("projects")
        .join(&repo_hash)
        .join("memory-notes.json");
    let persisted = fs::read_to_string(&notes_path).unwrap();
    assert!(!persisted.contains(SECRET), "{persisted}");
    assert!(persisted.contains("[REDACTED:"), "{persisted}");

    let meditate = run_cli(&ws, &xdg, &home, &["memory", "meditate"]);
    assert!(meditate.status.success(), "{meditate:?}");
    let out = String::from_utf8_lossy(&meditate.stdout);
    assert!(out.contains("Meditacion:"), "{out}");
    assert!(out.contains("restantes="), "{out}");
    assert!(!out.contains(SECRET), "{out}");

    let bad = run_cli(&ws, &xdg, &home, &["verify", "nope"]);
    assert_eq!(bad.status.code(), Some(2));
}

#[tokio::test]
async fn verify_pin_invalidation_blocks_doctor_until_repinned() {
    let ws = TempDirGuard::new("ws-verify-pin-invalid");
    let data = TempDirGuard::new("data-verify-pin-invalid");
    let skill_dir = write_verify_fixture(&ws.0, "verify-demo", "printf ok");
    let (core_tx, mut core_rx) = mpsc::channel::<CoreEvent>(256);
    let mut ctrl = make_controller(&ws, &data, core_tx);

    pin_verify(&mut ctrl, &mut core_rx, "verify-demo").await;
    let notices = drain_notices(&mut core_rx);
    assert!(
        notices.contains("Pin verificado para verify-demo:"),
        "{notices}"
    );
    assert!(verify_skill_pin(&ctrl.skill_store, &skill_dir).unwrap());

    let feature_path = skill_dir
        .join("references")
        .join("features")
        .join("login.md");
    let original = fs::read_to_string(&feature_path).unwrap();
    fs::write(&feature_path, format!("{original}\n- nota nueva\n")).unwrap();
    assert!(!verify_skill_pin(&ctrl.skill_store, &skill_dir).unwrap());

    assert!(ctrl.handle_slash_command("/verify list").await.unwrap());
    let notices = drain_notices(&mut core_rx);
    assert!(notices.contains("desactualizado"), "{notices}");

    assert!(ctrl
        .handle_slash_command("/verify doctor verify-demo")
        .await
        .unwrap());
    let notices = drain_notices(&mut core_rx);
    assert!(notices.contains("desactualizado"), "{notices}");
    assert!(!notices.contains("exit_code=0"), "{notices}");

    pin_verify(&mut ctrl, &mut core_rx, "verify-demo").await;
    let _ = drain_notices(&mut core_rx);
    assert!(ctrl
        .handle_slash_command("/verify doctor verify-demo")
        .await
        .unwrap());
    let notices = drain_notices(&mut core_rx);
    assert!(notices.contains("exit_code=0"), "{notices}");
    assert!(notices.contains("success=true"), "{notices}");
}

#[tokio::test]
async fn doctor_does_not_run_with_stale_pin_and_runs_after_repin() {
    let ws = TempDirGuard::new("ws-doctor-pin");
    let data = TempDirGuard::new("data-doctor-pin");
    let skill_dir = write_verify_fixture(
        &ws.0,
        "verify-demo",
        "sh -c 'printf ran > doctor-ran.txt; printf ok'",
    );
    let (core_tx, mut core_rx) = mpsc::channel::<CoreEvent>(256);
    let mut ctrl = make_controller(&ws, &data, core_tx);
    pin_verify(&mut ctrl, &mut core_rx, "verify-demo").await;
    let _ = drain_notices(&mut core_rx);
    assert!(verify_skill_pin(&ctrl.skill_store, &skill_dir).unwrap());

    let feature = skill_dir
        .join("references")
        .join("features")
        .join("login.md");
    let original = fs::read_to_string(&feature).unwrap();
    fs::write(&feature, format!("{original}\n- cambio\n")).unwrap();
    assert!(!verify_skill_pin(&ctrl.skill_store, &skill_dir).unwrap());

    assert!(ctrl
        .handle_slash_command("/verify doctor verify-demo")
        .await
        .unwrap());
    let notices = drain_notices(&mut core_rx);
    assert!(
        notices.contains("desactualizado") || notices.contains("sin pin"),
        "{notices}"
    );
    assert!(!notices.contains("exit_code=0"), "{notices}");
    assert!(!ws.0.join("doctor-ran.txt").exists());

    pin_verify(&mut ctrl, &mut core_rx, "verify-demo").await;
    let _ = drain_notices(&mut core_rx);
    assert!(ctrl
        .handle_slash_command("/verify doctor verify-demo")
        .await
        .unwrap());
    let notices = drain_notices(&mut core_rx);
    assert!(notices.contains("exit_code=0"), "{notices}");
    assert!(ws.0.join("doctor-ran.txt").exists());
}
