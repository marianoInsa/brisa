use brisa_core::platform::{ensure_private_dir, verify_private_permissions};
use brisa_core::security::Redactor;
use brisa_learn::{
    audit_comment_hygiene, CommentFindingKind, FrictionSignal, HygienePreference, MemoryStore,
    SignalKind, SignatureKey, SkillScope, DAY_MS,
};
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "brisa-learn-w3-mem-{prefix}-{}-{}",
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
    Redactor::from_key([7u8; 32])
}

fn signal(redactor: &Redactor, session: &str, seq: u64, ts: u64, text: &str) -> FrictionSignal {
    let redacted = redactor.redact(text);
    FrictionSignal {
        kind: SignalKind::ExplicitCorrectionHighSignal,
        session_id: session.into(),
        seq,
        ts_unix_ms: ts,
        excerpt: text.into(),
        signature: SignatureKey::from_text(&redacted),
        high_signal: true,
    }
}

#[test]
fn reflect_persists_redacted_private_notes_and_dedups_signatures() {
    let tmp = TempDirGuard::new("reflect");
    let workspace = tmp.0.join("workspace");
    let data = tmp.0.join("data");
    fs::create_dir_all(&workspace).unwrap();
    ensure_private_dir(&data).unwrap();
    let mut redactor = redactor();
    redactor.register_session_secret("supersecret-token-123");
    let now = 1_700_000_000_000u64;
    let text = "En realidad no uses unwrap con supersecret-token-123";

    let mut store = MemoryStore::new(&data, &workspace).unwrap();
    let touched = store
        .reflect(
            &[
                signal(&redactor, "s1", 1, now - 2_000, text),
                signal(&redactor, "s2", 1, now - 1_000, text),
            ],
            now,
            &redactor,
        )
        .unwrap();
    assert_eq!(touched.len(), 1);
    assert_eq!(touched[0].occurrences, 2);
    assert_eq!(touched[0].sessions.len(), 2);

    let path = store.path();
    assert!(path.ends_with("memory-notes.json"));
    assert!(path.starts_with(&data));
    verify_private_permissions(&path).unwrap();
    let persisted = fs::read_to_string(&path).unwrap();
    assert!(!persisted.contains("supersecret-token-123"));
    assert!(persisted.contains("[REDACTED:"));

    let reloaded = MemoryStore::new(&data, &workspace).unwrap();
    assert_eq!(reloaded.notes().len(), 1);
    assert!(!reloaded.notes()[0].text.contains("supersecret-token-123"));
}

#[test]
fn ruminate_mines_jsonl_sessions_into_notes() {
    let tmp = TempDirGuard::new("ruminate");
    let workspace = tmp.0.join("workspace");
    let data = tmp.0.join("data");
    let sessions = tmp.0.join("sessions");
    fs::create_dir_all(&workspace).unwrap();
    ensure_private_dir(&data).unwrap();
    fs::create_dir_all(&sessions).unwrap();
    let now = 1_700_000_000_000u64;
    let jsonl = format!(
        "{{\"schema_version\":1,\"seq\":1,\"ts_unix_ms\":{},\"event\":{{\"type\":\"message_appended\",\"role\":\"assistant\",\"content\":\"listo\"}}}}\n{{\"schema_version\":1,\"seq\":2,\"ts_unix_ms\":{},\"event\":{{\"type\":\"message_appended\",\"role\":\"user\",\"content\":\"En realidad no es así, corrige el puerto\"}}}}\n",
        now - 2_000,
        now - 1_000
    );
    fs::write(sessions.join("s1.jsonl"), jsonl).unwrap();

    let redactor = redactor();
    let mut store = MemoryStore::new(&data, &workspace).unwrap();
    let notes = store.ruminate(&sessions, now, 30, &redactor).unwrap();
    assert!(!notes.is_empty());
    assert!(store.path().exists());
    let persisted = fs::read_to_string(store.path()).unwrap();
    assert!(persisted.contains("corrige el puerto"));
}

#[test]
fn meditate_prunes_promotes_and_detects_contradictions_with_active_skills() {
    let tmp = TempDirGuard::new("meditate");
    let workspace = tmp.0.join("workspace");
    let data = tmp.0.join("data");
    fs::create_dir_all(&workspace).unwrap();
    ensure_private_dir(&data).unwrap();
    let redactor = redactor();
    let now = 1_700_000_000_000u64;
    let old_ts = now - 70 * DAY_MS;

    let mut store = MemoryStore::new(&data, &workspace).unwrap();
    store
        .reflect(
            &[
                signal(
                    &redactor,
                    "s-old",
                    1,
                    old_ts,
                    "Nota vieja sobre estilos de borde",
                ),
                signal(
                    &redactor,
                    "s-r1",
                    1,
                    now - 3_000,
                    "Siempre valida entradas vacías",
                ),
                signal(
                    &redactor,
                    "s-r2",
                    1,
                    now - 2_000,
                    "Siempre valida entradas vacías",
                ),
                signal(
                    &redactor,
                    "s-r3",
                    1,
                    now - 1_000,
                    "Siempre valida entradas vacías",
                ),
                signal(
                    &redactor,
                    "s-c",
                    1,
                    now - 1_000,
                    "No uses unwrap en producción",
                ),
            ],
            now,
            &redactor,
        )
        .unwrap();
    let old_id = store
        .notes()
        .iter()
        .find(|note| note.text.contains("Nota vieja"))
        .unwrap()
        .id
        .clone();
    let recurrent_id = store
        .notes()
        .iter()
        .find(|note| note.text.contains("Siempre valida"))
        .unwrap()
        .id
        .clone();
    let contradictory_id = store
        .notes()
        .iter()
        .find(|note| note.text.contains("No uses unwrap"))
        .unwrap()
        .id
        .clone();

    let active = vec![brisa_learn::ActiveSkill {
        id: "rust-errors".into(),
        scope: SkillScope::Project,
        name: "rust-errors".into(),
        description: "Manejo de errores".into(),
        triggers: vec!["unwrap".into()],
        priority: None,
        rule: "Usa unwrap en producción".into(),
    }];
    let report = store.meditate(&active, now, &redactor).unwrap();
    assert!(report.pruned.contains(&old_id));
    assert!(report.promotion_pending.contains(&recurrent_id));
    assert!(report.promoted.is_empty());
    assert!(report.contradictions.iter().any(|contradiction| {
        contradiction.note_id == contradictory_id && contradiction.skill_id == "rust-errors"
    }));
    assert_eq!(report.remaining_notes, 2);
    assert!(store.note(&old_id).is_none());
    let pending_note = store.note(&recurrent_id).unwrap();
    assert!(!pending_note.promoted);
    assert!(pending_note.promotion_pending);
    assert_eq!(store.note(&contradictory_id).unwrap().occurrences, 1);

    let approved = store
        .approve_principle(&recurrent_id, now + 1, &redactor)
        .unwrap();
    assert!(approved.promoted);
    assert!(!approved.promotion_pending);
    assert!(store.note(&recurrent_id).unwrap().promoted);
}

#[test]
fn comment_hygiene_prefers_contract_tests_linters_and_types_without_editing() {
    let source = concat!(
        "// esto simplemente suma uno a i\n",
        "i += 1;\n",
        "// TODO arreglar esto\n",
        "// nunca debe persistirse una sesión vacía\n",
        "// esto es solo formato de estilo\n",
        "// esto es el tipo Option que evita nulos\n",
        "assert!(!empty);\n",
    );
    let report = audit_comment_hygiene(source);
    assert!(report
        .findings
        .iter()
        .any(|finding| finding.kind == CommentFindingKind::RedundantNarrative));
    assert!(report
        .findings
        .iter()
        .any(|finding| finding.kind == CommentFindingKind::StaleTodo));
    assert!(report
        .findings
        .iter()
        .any(|finding| finding.preference == HygienePreference::ContractTest));
    assert!(report
        .findings
        .iter()
        .any(|finding| finding.preference == HygienePreference::Linter));
    assert!(report
        .findings
        .iter()
        .any(|finding| finding.preference == HygienePreference::Type));
    assert_eq!(report.findings.len(), 5);
}
