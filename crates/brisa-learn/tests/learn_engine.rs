use brisa_core::platform::{canonical_repo_hash, ensure_private_dir, verify_private_permissions};
use brisa_core::security::Redactor;
use brisa_core::session::{append_record, crc32::crc32, SessionEvent, SessionRecordEnvelope};
use brisa_learn::{
    scan_sessions_dir, signature::SignatureKey, ConflictKind, FrictionSignal, LearnMonitor,
    LearnState, SignalKind, SkillScope, DAY_MS,
};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "brisa-learn-{prefix}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&path).expect("temp dir");
        Self(path)
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn test_redactor() -> Redactor {
    Redactor::from_key([7u8; 32])
}

fn session_created(session_id: &str) -> SessionEvent {
    SessionEvent::SessionCreated {
        session_id: session_id.to_string(),
        parent_id: None,
        provider: "test".into(),
        model: "test-model".into(),
        title: "synthetic".into(),
    }
}

fn assistant(content: &str) -> SessionEvent {
    SessionEvent::MessageAppended {
        role: "assistant".into(),
        content: content.into(),
    }
}

fn user(content: &str) -> SessionEvent {
    SessionEvent::MessageAppended {
        role: "user".into(),
        content: content.into(),
    }
}

fn write_session(
    sessions_dir: &Path,
    session_id: &str,
    records: Vec<(u64, SessionEvent)>,
    redactor: &Redactor,
) {
    let path = sessions_dir.join(format!("{session_id}.jsonl"));
    for (idx, (ts, event)) in records.into_iter().enumerate() {
        append_record(&path, (idx + 1) as u64, ts, &event, redactor).expect("append record");
    }
}

fn write_raw_session(path: &Path, records: Vec<(u64, SessionEvent)>) {
    let mut bytes = Vec::new();
    for (idx, (ts, event)) in records.into_iter().enumerate() {
        let event_bytes = serde_json::to_vec(&event).unwrap();
        let envelope = SessionRecordEnvelope {
            schema_version: 1,
            seq: (idx + 1) as u64,
            ts_unix_ms: ts,
            crc32: crc32(&event_bytes),
            event,
        };
        bytes.extend_from_slice(&serde_json::to_vec(&envelope).unwrap());
        bytes.push(b'\n');
    }
    fs::write(path, bytes).expect("write raw session");
}

fn live_signal(session_id: &str, seq: u64, ts: u64, text: &str) -> FrictionSignal {
    FrictionSignal {
        kind: SignalKind::ExplicitCorrectionHighSignal,
        session_id: session_id.into(),
        seq,
        ts_unix_ms: ts,
        excerpt: text.into(),
        signature: SignatureKey::from_text(text),
        high_signal: true,
    }
}

fn workspace_and_data(tmp: &TempDirGuard) -> (PathBuf, PathBuf) {
    let workspace = tmp.0.join("workspace");
    let data = tmp.0.join("data");
    fs::create_dir_all(&workspace).unwrap();
    ensure_private_dir(&data).unwrap();
    (workspace, data)
}

#[test]
fn ten_sessions_yield_one_proposal_for_recurrent_cluster_only() {
    let tmp = TempDirGuard::new("10sessions");
    let (workspace, data) = workspace_and_data(&tmp);
    let sessions_dir = data.join("sessions");
    fs::create_dir_all(&sessions_dir).unwrap();
    let redactor = test_redactor();
    let base = 1_700_000_000_000u64;
    let now = base + 60_000;

    let unique = [
        "Corrige el archivo README, falta la sección de instalación",
        "En realidad el puerto debe ser 8080 no 3000",
        "Te dije que uses comillas simples en SQL",
        "Está mal el cálculo de impuestos",
        "Incorrecto, la fecha debe ir en formato ISO",
        "Vuelve a ejecutar las pruebas de integración",
        "Error en la importación del módulo contable",
    ];
    for (idx, correction) in unique.iter().enumerate() {
        let sid = format!("unique-{idx}");
        write_session(
            &sessions_dir,
            &sid,
            vec![
                (base + 1_000, session_created(&sid)),
                (base + 2_000, assistant("Listo, apliqué el cambio.")),
                (base + 3_000, user(correction)),
            ],
            &redactor,
        );
    }

    let recurrent = [
        "Corrige: no uses unwrap en producción",
        "En realidad no uses unwrap en producción",
        "Te dije: no uses unwrap en producción",
    ];
    for (idx, correction) in recurrent.iter().enumerate() {
        let sid = format!("rec-{idx}");
        write_session(
            &sessions_dir,
            &sid,
            vec![
                (base + 1_000, session_created(&sid)),
                (base + 2_000, assistant("Usé unwrap para simplificar.")),
                (base + 3_000, user(correction)),
            ],
            &redactor,
        );
    }

    let signals = scan_sessions_dir(&sessions_dir, now, 30, &redactor).expect("scan");
    assert_eq!(signals.len(), 10);
    assert!(signals.iter().all(|signal| signal.high_signal));

    let mut monitor = LearnMonitor::new(&data, &workspace, redactor).expect("monitor");
    let created = monitor
        .scan_sessions_and_record(&sessions_dir, now)
        .expect("ingest");
    assert_eq!(created.len(), 1);
    assert_eq!(monitor.pending_proposals().len(), 1);

    let proposal = &monitor.pending_proposals()[0];
    assert_eq!(proposal.session_count, 3);
    assert_eq!(proposal.evidence.len(), 3);
    let ev_sessions: BTreeSet<&str> = proposal
        .evidence
        .iter()
        .map(|ev| ev.session_id.as_str())
        .collect();
    assert_eq!(ev_sessions, BTreeSet::from(["rec-0", "rec-1", "rec-2"]));
    for idx in 0..unique.len() {
        assert!(!ev_sessions.contains(format!("unique-{idx}").as_str()));
    }
}

#[test]
fn four_repetitions_in_single_session_never_propose() {
    let tmp = TempDirGuard::new("onesession");
    let (workspace, data) = workspace_and_data(&tmp);
    let sessions_dir = data.join("sessions");
    fs::create_dir_all(&sessions_dir).unwrap();
    let redactor = test_redactor();
    let base = 1_700_000_000_000u64;
    let now = base + 60_000;

    let variants = [
        "Corrige: no uses unwrap en producción",
        "En realidad no uses unwrap en producción",
        "Te dije: no uses unwrap en producción",
        "Corrige no uses unwrap producción por favor",
    ];
    let mut records = vec![(base, session_created("single"))];
    for (idx, correction) in variants.iter().enumerate() {
        let ts = base + 100 + (idx as u64) * 10;
        records.push((ts, assistant("Usé unwrap otra vez.")));
        records.push((ts + 5, user(correction)));
    }
    write_session(&sessions_dir, "single", records, &redactor);

    let signals = scan_sessions_dir(&sessions_dir, now, 30, &redactor).expect("scan");
    assert_eq!(signals.len(), 4);

    let mut monitor = LearnMonitor::new(&data, &workspace, redactor).expect("monitor");
    let created = monitor
        .scan_sessions_and_record(&sessions_dir, now)
        .expect("ingest");
    assert!(created.is_empty());
    assert!(monitor.pending_proposals().is_empty());
}

#[test]
fn secret_in_correction_is_redacted_in_state_and_proposal() {
    let tmp = TempDirGuard::new("secret");
    let (workspace, data) = workspace_and_data(&tmp);
    let sessions_dir = data.join("sessions");
    fs::create_dir_all(&sessions_dir).unwrap();
    let redactor = test_redactor();
    let base = 1_700_000_000_000u64;
    let now = base + 60_000;
    let secret = "sk-test-1234567890ABCDEF";

    let correction = format!("Corrige: no uses la clave {secret} en producción");
    for idx in 0..3 {
        let sid = format!("secret-{idx}");
        let path = sessions_dir.join(format!("{sid}.jsonl"));
        write_raw_session(
            &path,
            vec![
                (base + 1_000, session_created(&sid)),
                (base + 2_000, assistant("Usé la configuración por defecto.")),
                (base + 3_000, user(&correction)),
            ],
        );
    }

    let mut monitor = LearnMonitor::new(&data, &workspace, redactor).expect("monitor");
    let created = monitor
        .scan_sessions_and_record(&sessions_dir, now)
        .expect("ingest");
    assert_eq!(created.len(), 1);
    let proposal = &monitor.pending_proposals()[0];
    let proposal_json = serde_json::to_string(proposal).unwrap();
    assert!(!proposal_json.contains(secret));
    assert!(!proposal.problem_summary.contains(secret));
    assert!(!proposal.proposed_instruction.contains(secret));
    assert!(proposal
        .evidence
        .iter()
        .all(|ev| !ev.excerpt.contains(secret)));
    assert!(proposal
        .evidence
        .iter()
        .any(|ev| ev.excerpt.contains("[REDACTED:")));

    let state_json = fs::read_to_string(monitor.state_path()).expect("state file");
    assert!(!state_json.contains(secret));
    assert!(!state_json.contains("1234567890ABCDEF"));
    assert!(state_json.contains("[REDACTED:"));
}

#[test]
fn window_expiry_prunes_old_signals_and_drops_stale_proposal() {
    let tmp = TempDirGuard::new("window");
    let (workspace, data) = workspace_and_data(&tmp);
    let redactor = test_redactor();
    let now = 1_700_000_000_000u64;
    let mut monitor = LearnMonitor::new(&data, &workspace, redactor).expect("monitor");

    let signals = vec![
        live_signal(
            "s1",
            1,
            now - 3_000,
            "Corrige: no uses unwrap en producción",
        ),
        live_signal(
            "s1",
            2,
            now - 2_000,
            "En realidad no uses unwrap en producción",
        ),
        live_signal(
            "s2",
            1,
            now - 1_000,
            "Te dije: no uses unwrap en producción",
        ),
    ];
    assert_eq!(monitor.observe(&signals, now).unwrap().len(), 1);
    assert_eq!(monitor.pending_proposals().len(), 1);

    let later = now + 31 * DAY_MS;
    assert!(monitor.observe(&[], later).unwrap().is_empty());
    assert!(monitor.state().signals.is_empty());
    assert!(monitor.pending_proposals().is_empty());
}

#[test]
fn dedupes_cluster_and_updates_pending_evidence() {
    let tmp = TempDirGuard::new("dedupe");
    let (workspace, data) = workspace_and_data(&tmp);
    let redactor = test_redactor();
    let now = 1_700_000_000_000u64;
    let mut monitor = LearnMonitor::new(&data, &workspace, redactor).expect("monitor");

    let first = vec![
        live_signal(
            "s1",
            1,
            now - 3_000,
            "Corrige: no uses unwrap en producción",
        ),
        live_signal(
            "s2",
            1,
            now - 2_000,
            "En realidad no uses unwrap en producción",
        ),
        live_signal(
            "s3",
            1,
            now - 1_000,
            "Te dije: no uses unwrap en producción",
        ),
    ];
    let created = monitor.observe(&first, now).unwrap();
    assert_eq!(created.len(), 1);
    let id = created[0].id.clone();

    let fourth = live_signal("s4", 1, now + 500, "Corrige no uses unwrap producción");
    assert!(monitor.observe(&[fourth], now + 1_000).unwrap().is_empty());
    assert_eq!(monitor.pending_proposals().len(), 1);
    let pending = &monitor.pending_proposals()[0];
    assert_eq!(pending.id, id);
    assert_eq!(pending.signal_count, 4);
    assert_eq!(pending.session_count, 4);
    assert_eq!(pending.created_at_ms, now);
    assert_eq!(pending.updated_at_ms, now + 1_000);

    // Reingesta idempotente de una señal ya registrada.
    assert!(monitor
        .record_signal(first[0].clone(), now + 2_000)
        .unwrap()
        .is_none());
    assert_eq!(monitor.pending_proposals()[0].evidence.len(), 4);
}

#[test]
fn dismissing_a_proposal_starts_thirty_day_cooldown() {
    let tmp = TempDirGuard::new("cooldown");
    let (workspace, data) = workspace_and_data(&tmp);
    let redactor = test_redactor();
    let now = 1_700_000_000_000u64;
    let mut monitor = LearnMonitor::new(&data, &workspace, redactor).expect("monitor");

    let initial = vec![
        live_signal(
            "s1",
            1,
            now - 3_000,
            "Corrige: no uses unwrap en producción",
        ),
        live_signal(
            "s2",
            1,
            now - 2_000,
            "En realidad no uses unwrap en producción",
        ),
        live_signal(
            "s2",
            2,
            now - 1_000,
            "Te dije: no uses unwrap en producción",
        ),
    ];
    let created = monitor.observe(&initial, now).unwrap();
    assert_eq!(created.len(), 1);
    let id = created[0].id.clone();
    assert!(monitor.dismiss_proposal(&id, now).unwrap());
    assert!(!monitor.dismiss_proposal(&id, now).unwrap());
    assert!(monitor.pending_proposals().is_empty());

    let retry_time = now + DAY_MS;
    let retry = vec![
        live_signal("s3", 1, retry_time, "Corrige: no uses unwrap en producción"),
        live_signal(
            "s4",
            1,
            retry_time,
            "En realidad no uses unwrap en producción",
        ),
        live_signal("s4", 2, retry_time, "Te dije: no uses unwrap en producción"),
    ];
    assert!(monitor.observe(&retry, retry_time).unwrap().is_empty());
    assert!(monitor.pending_proposals().is_empty());

    let after_cooldown = now + 31 * DAY_MS;
    let fresh = vec![
        live_signal(
            "s5",
            1,
            after_cooldown,
            "Corrige: no uses unwrap en producción",
        ),
        live_signal(
            "s6",
            1,
            after_cooldown,
            "En realidad no uses unwrap en producción",
        ),
        live_signal(
            "s6",
            2,
            after_cooldown,
            "Te dije: no uses unwrap en producción",
        ),
    ];
    let created_again = monitor.observe(&fresh, after_cooldown).unwrap();
    assert_eq!(created_again.len(), 1);
    assert_eq!(monitor.pending_proposals().len(), 1);
}

#[test]
fn conflict_against_project_global_and_repo_private_skills_is_recorded() {
    let tmp = TempDirGuard::new("conflicts");
    let (workspace, data) = workspace_and_data(&tmp);
    let redactor = test_redactor();
    let repo_hash = canonical_repo_hash(&workspace).unwrap();

    let project_dir = workspace.join(".agents/skills/proj-unwrap");
    fs::create_dir_all(&project_dir).unwrap();
    fs::write(
        project_dir.join("SKILL.md"),
        "---\nname: proj-unwrap\ndescription: Evitar unwrap\nmetadata:\n  brisa:\n    schema: 1\n    triggers:\n      - unwrap\n    priority: high\n---\n## Regla\nUsa unwrap solo en tests.\n",
    )
    .unwrap();

    let global_root = tmp.0.join("global-skills");
    let global_dir = global_root.join("global-prod");
    fs::create_dir_all(&global_dir).unwrap();
    fs::write(
        global_dir.join("SKILL.md"),
        "---\nname: global-prod\ndescription: Producción\nmetadata:\n  brisa:\n    schema: 1\n    triggers: [produccion]\n---\n## Regla\nRevisa producción antes de cerrar.\n",
    )
    .unwrap();

    ensure_private_dir(&data.join("projects")).unwrap();
    let private_root = data.join("projects").join(&repo_hash);
    ensure_private_dir(&private_root).unwrap();
    let private_dir = private_root.join("skills/priv-clave");
    fs::create_dir_all(&private_dir).unwrap();
    fs::write(
        private_dir.join("SKILL.md"),
        "---\nname: priv-clave\ndescription: Claves\nmetadata:\n  brisa:\n    schema: 1\n    triggers:\n      - clave\n---\n## Regla\nNunca expongas una clave.\n",
    )
    .unwrap();

    let now = 1_700_000_000_000u64;
    let mut store =
        brisa_learn::SkillStore::new_with_global_dir(&data, &workspace, &global_root).unwrap();
    store.approve_trust().unwrap();
    let mut monitor = LearnMonitor::new(&data, &workspace, redactor)
        .expect("monitor")
        .with_global_skills_dir(Some(global_root));
    let signals = vec![
        live_signal(
            "s1",
            1,
            now - 3_000,
            "Corrige: no uses la clave unwrap en producción",
        ),
        live_signal(
            "s2",
            1,
            now - 2_000,
            "En realidad no uses la clave unwrap en producción",
        ),
        live_signal(
            "s2",
            2,
            now - 1_000,
            "Te dije: no uses la clave unwrap en producción",
        ),
    ];
    let created = monitor.observe(&signals, now).unwrap();
    assert_eq!(created.len(), 1);
    let proposal = &monitor.pending_proposals()[0];
    let ids: BTreeSet<&str> = proposal
        .conflicts_with
        .iter()
        .map(|conflict| conflict.skill_id.as_str())
        .collect();
    assert!(ids.contains("proj-unwrap"));
    assert!(ids.contains("global-prod"));
    assert!(ids.contains("priv-clave"));
    let scopes: BTreeSet<SkillScope> = proposal
        .conflicts_with
        .iter()
        .map(|conflict| conflict.scope)
        .collect();
    assert!(scopes.contains(&SkillScope::Project));
    assert!(scopes.contains(&SkillScope::Global));
    assert!(scopes.contains(&SkillScope::RepoPrivate));
    let project_conflict = proposal
        .conflicts_with
        .iter()
        .find(|conflict| conflict.skill_id == "proj-unwrap")
        .unwrap();
    assert_eq!(project_conflict.kind, ConflictKind::RuleContradiction);
}

#[test]
fn persists_private_state_and_roundtrips_json() {
    let tmp = TempDirGuard::new("persist");
    let (workspace, data) = workspace_and_data(&tmp);
    let redactor = test_redactor();
    let now = 1_700_000_000_000u64;

    let mut monitor = LearnMonitor::new(&data, &workspace, redactor.clone()).expect("monitor");
    let signals = vec![
        live_signal(
            "s1",
            1,
            now - 3_000,
            "Corrige: no uses unwrap en producción",
        ),
        live_signal(
            "s2",
            1,
            now - 2_000,
            "En realidad no uses unwrap en producción",
        ),
        live_signal(
            "s2",
            2,
            now - 1_000,
            "Te dije: no uses unwrap en producción",
        ),
    ];
    assert_eq!(monitor.observe(&signals, now).unwrap().len(), 1);

    let state_path = monitor.state_path();
    assert!(state_path.exists());
    verify_private_permissions(&state_path).expect("state file private");
    verify_private_permissions(state_path.parent().unwrap()).expect("state dir private");

    let raw = fs::read_to_string(&state_path).unwrap();
    let parsed: LearnState = serde_json::from_str(&raw).unwrap();
    assert_eq!(&parsed, monitor.state());

    let reloaded = LearnMonitor::new(&data, &workspace, redactor.clone()).expect("reload");
    assert_eq!(reloaded.state(), monitor.state());
    assert_eq!(reloaded.pending_proposals().len(), 1);

    let mut to_reset = reloaded;
    to_reset.reset().unwrap();
    assert!(!state_path.exists());
    assert!(to_reset.pending_proposals().is_empty());
    let fresh = LearnMonitor::new(&data, &workspace, redactor).expect("fresh");
    assert_eq!(fresh.state(), &LearnState::default());
}

#[test]
fn empty_or_missing_sessions_dir_is_ok() {
    let tmp = TempDirGuard::new("missing");
    let redactor = test_redactor();
    let missing = tmp.0.join("does-not-exist");
    let signals = scan_sessions_dir(&missing, 1_000, 30, &redactor).expect("scan missing");
    assert!(signals.is_empty());
}
