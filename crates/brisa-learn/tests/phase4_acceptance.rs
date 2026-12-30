use brisa_core::platform::ensure_private_dir;
use brisa_core::security::Redactor;
use brisa_core::session::{append_record, SessionEvent};
use brisa_learn::{
    approve_draft, compute_snapshot, FrictionSignal, LearnMonitor, SignalKind, SignatureKey,
    SkillMetricsStore, SkillScope, SkillStore,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "brisa-phase4-accept-{prefix}-{}-{}",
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

fn redactor() -> Redactor {
    Redactor::from_key([13u8; 32])
}

fn setup(tmp: &TempDirGuard) -> (PathBuf, PathBuf, PathBuf) {
    let workspace = tmp.0.join("workspace");
    let data = tmp.0.join("data");
    let global = tmp.0.join("global-skills");
    fs::create_dir_all(&workspace).unwrap();
    ensure_private_dir(&data).unwrap();
    (workspace, data, global)
}

fn write_session(sessions_dir: &Path, session_id: &str, ts: u64, user_text: &str) {
    let redactor = redactor();
    let path = sessions_dir.join(format!("{session_id}.jsonl"));
    append_record(
        &path,
        1,
        ts,
        &SessionEvent::SessionCreated {
            session_id: session_id.into(),
            parent_id: None,
            provider: "test".into(),
            model: "test-model".into(),
            title: "synthetic".into(),
        },
        &redactor,
    )
    .unwrap();
    append_record(
        &path,
        2,
        ts + 1,
        &SessionEvent::MessageAppended {
            role: "assistant".into(),
            content: "Listo, apliqué el cambio.".into(),
        },
        &redactor,
    )
    .unwrap();
    append_record(
        &path,
        3,
        ts + 2,
        &SessionEvent::MessageAppended {
            role: "user".into(),
            content: user_text.into(),
        },
        &redactor,
    )
    .unwrap();
}

fn signal(session_id: &str, seq: u64, ts: u64, text: &str) -> FrictionSignal {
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

fn recurrent_cluster(now: u64) -> Vec<FrictionSignal> {
    vec![
        signal(
            "s1",
            1,
            now - 3_000,
            "Corrige: no uses unwrap en producción",
        ),
        signal(
            "s2",
            1,
            now - 2_000,
            "En realidad no uses unwrap en producción",
        ),
    ]
}

#[test]
fn ca003_single_correction_and_single_session_never_propose_in_scan_or_live() {
    let tmp = TempDirGuard::new("ca003");
    let (workspace, data, global) = setup(&tmp);
    let sessions_dir = data.join("sessions");
    fs::create_dir_all(&sessions_dir).unwrap();
    let base = 1_700_000_000_000u64;
    let now = base + 60_000;

    // Corrección única en una sola sesión: 0 propuestas.
    write_session(
        &sessions_dir,
        "unique-one",
        base,
        "Corrige: cambia el color del botón a azul",
    );

    let mut monitor = LearnMonitor::new(&data, &workspace, redactor())
        .unwrap()
        .with_global_skills_dir(Some(global.clone()));
    assert!(monitor
        .scan_sessions_and_record(&sessions_dir, now)
        .unwrap()
        .is_empty());
    assert!(monitor.pending_proposals().is_empty());

    // En vivo: una corrección aislada y varias repeticiones dentro de la misma sesión no proponen.
    let live_text = "Corrige: usa comillas simples en SQL";
    assert!(monitor
        .record_signal(signal("live-one", 1, now - 1_000, live_text), now)
        .unwrap()
        .is_none());
    let same_session_text = "Corrige: ordena los imports alfabéticamente";
    for seq in 1..=4 {
        assert!(monitor
            .record_signal(
                signal("live-same-session", seq, now - 500 + seq, same_session_text,),
                now,
            )
            .unwrap()
            .is_none());
    }
    assert!(monitor.pending_proposals().is_empty());

    // En vivo: el mismo patrón en dos sesiones distintas sí cruza el umbral.
    let recurrent_text = "Corrige: no uses números mágicos en pruebas";
    assert!(monitor
        .record_signal(signal("live-a", 1, now - 300, recurrent_text), now)
        .unwrap()
        .is_none());
    let created = monitor
        .record_signal(signal("live-b", 1, now - 200, recurrent_text), now)
        .unwrap()
        .expect("live proposal");
    assert_eq!(created.session_count, 2);
    assert_eq!(created.evidence.len(), 2);
    assert_eq!(monitor.pending_proposals().len(), 1);
}

#[test]
fn ca004_draft_keeps_session_turn_evidence_and_only_activates_on_explicit_approval() {
    let tmp = TempDirGuard::new("ca004");
    let (workspace, data, global) = setup(&tmp);
    let now = 1_700_000_000_000u64;
    let mut monitor = LearnMonitor::new(&data, &workspace, redactor())
        .unwrap()
        .with_global_skills_dir(Some(global.clone()));
    let mut store = SkillStore::new_with_global_dir(&data, &workspace, &global).unwrap();

    let signals = vec![
        signal(
            "session-alpha",
            4,
            now - 2_000,
            "Corrige: no uses unwrap en producción",
        ),
        signal(
            "session-beta",
            9,
            now - 1_000,
            "En realidad no uses unwrap en producción",
        ),
    ];
    let proposals = monitor.observe(&signals, now).unwrap();
    assert_eq!(proposals.len(), 1);
    let draft = monitor.pending_drafts().remove(0);
    assert_eq!(draft.evidence.len(), 2);
    let alpha = draft
        .evidence
        .iter()
        .find(|ev| ev.session_id == "session-alpha")
        .expect("alpha evidence");
    assert_eq!(alpha.seq, 4);
    assert_eq!(alpha.ts_unix_ms, now - 2_000);
    assert_eq!(alpha.kind, SignalKind::ExplicitCorrectionHighSignal);
    assert!(!alpha.excerpt.is_empty());
    let beta = draft
        .evidence
        .iter()
        .find(|ev| ev.session_id == "session-beta")
        .expect("beta evidence");
    assert_eq!(beta.seq, 9);
    assert_eq!(beta.ts_unix_ms, now - 1_000);

    // Sin aprobación humana explícita no existe archivo ni inyección activa.
    assert!(store.active_for_injection().unwrap().is_empty());
    assert!(store.active_skill_ids().unwrap().is_empty());
    assert!(!store
        .skill_path(SkillScope::Project, &draft.id)
        .unwrap()
        .exists());
    assert!(!store
        .skill_path(SkillScope::RepoPrivate, &draft.id)
        .unwrap()
        .exists());

    let entry = approve_draft(
        &mut monitor,
        &mut store,
        &draft.id,
        SkillScope::RepoPrivate,
        now,
    )
    .unwrap();
    assert!(entry.active);
    assert_eq!(store.active_skill_ids().unwrap(), vec![draft.id.clone()]);
    assert!(store
        .skill_path(SkillScope::RepoPrivate, &draft.id)
        .unwrap()
        .exists());
    assert!(monitor.pending_proposals().is_empty());
}

#[test]
fn ca005_metrics_show_measurable_correction_reduction_after_skill_approval() {
    let tmp = TempDirGuard::new("ca005");
    let (workspace, data, global) = setup(&tmp);
    let now = 1_700_000_000_000u64;
    let mut monitor = LearnMonitor::new(&data, &workspace, redactor())
        .unwrap()
        .with_global_skills_dir(Some(global.clone()));
    let mut store = SkillStore::new_with_global_dir(&data, &workspace, &global).unwrap();

    let proposals = monitor.observe(&recurrent_cluster(now), now).unwrap();
    assert_eq!(proposals.len(), 1);
    let skill_id = proposals[0].id.clone();
    approve_draft(
        &mut monitor,
        &mut store,
        &skill_id,
        SkillScope::RepoPrivate,
        now,
    )
    .unwrap();

    let mut metrics = SkillMetricsStore::new(&data, &workspace).unwrap();
    assert!(metrics.counters(&skill_id).is_some());

    // Antes de aplicar la habilidad: 4 sesiones, 3 con corrección humana.
    for idx in 0..4 {
        assert!(metrics
            .record_session(&format!("before-{idx}"), now + 10 + idx)
            .unwrap());
    }
    for idx in 0..3 {
        assert!(metrics
            .record_intervention(&format!("before-{idx}"), now + 20 + idx)
            .unwrap());
    }
    let before = compute_snapshot(&metrics, &monitor).unwrap();
    assert!((before.corrections_per_session - 0.75).abs() < 0.01);
    assert!((before.autonomy_rate_pct - 25.0).abs() < 0.01);
    assert!((before.skill_effectiveness_pct - 0.0).abs() < 0.01);
    assert_eq!(before.active_skills_count, 1);

    // Después de aprobar y aplicar la habilidad: 6 sesiones nuevas sin correcciones.
    let skills_used = [skill_id.clone()];
    for idx in 0..6 {
        assert!(metrics
            .record_session_with_skills(&format!("after-{idx}"), &skills_used, now + 100 + idx)
            .unwrap());
    }
    let after = compute_snapshot(&metrics, &monitor).unwrap();
    assert!((after.corrections_per_session - 0.30).abs() < 0.01);
    assert!((after.autonomy_rate_pct - 70.0).abs() < 0.01);
    assert!((after.skill_effectiveness_pct - 100.0).abs() < 0.01);
    assert!(after.corrections_per_session < before.corrections_per_session);
    assert!(after.autonomy_rate_pct > before.autonomy_rate_pct);
    assert_eq!(metrics.counters(&skill_id).unwrap().invocations, 6);
    assert_eq!(metrics.counters(&skill_id).unwrap().sessions_used, 6);
}
