use brisa_core::platform::{ensure_private_dir, verify_private_permissions};
use brisa_core::security::Redactor;
use brisa_learn::{
    approve_draft, build_synthesis_payload, compute_snapshot, discard_draft, edit_draft,
    list_pending_drafts, DraftEdit, FrictionSignal, LearnError, LearnMonitor, SignalKind,
    SignatureKey, SkillMetricsStore, SkillScope, SkillStatus, SkillStore, DAY_MS,
};
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "brisa-learn-w2-{prefix}-{}-{}",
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
    Redactor::from_key([9u8; 32])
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

fn setup(tmp: &TempDirGuard) -> (PathBuf, PathBuf, PathBuf) {
    let workspace = tmp.0.join("workspace");
    let data = tmp.0.join("data");
    let global = tmp.0.join("global-skills");
    fs::create_dir_all(&workspace).unwrap();
    ensure_private_dir(&data).unwrap();
    (workspace, data, global)
}

fn cluster_signals(now: u64) -> Vec<FrictionSignal> {
    vec![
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
    ]
}

fn monitor_with_proposal(
    tmp: &TempDirGuard,
) -> (
    LearnMonitor,
    SkillStore,
    PathBuf,
    PathBuf,
    PathBuf,
    u64,
    String,
) {
    let (workspace, data, global) = setup(tmp);
    let now = 1_700_000_000_000u64;
    let mut monitor = LearnMonitor::new(&data, &workspace, test_redactor())
        .unwrap()
        .with_global_skills_dir(Some(global.clone()));
    let created = monitor.observe(&cluster_signals(now), now).unwrap();
    assert_eq!(created.len(), 1);
    let id = created[0].id.clone();
    let store = SkillStore::new_with_global_dir(&data, &workspace, &global).unwrap();
    (monitor, store, workspace, data, global, now, id)
}

fn external_skill_content(name: &str, rule: &str) -> String {
    format!("---\nname: {name}\ndescription: Habilidad externa manual\n---\n## Regla\n{rule}\n")
}

fn brisa_skill_content(name: &str, rule: &str, triggers: &[&str]) -> String {
    let triggers_yaml = triggers
        .iter()
        .map(|t| format!("      - {t}\n"))
        .collect::<String>();
    format!(
        "---\nname: {name}\ndescription: \"Habilidad de prueba\"\nmetadata:\n  brisa:\n    schema: 1\n    approved_at: 1700000000000\n    priority: high\n    triggers:\n{triggers_yaml}    evidence:\n      - \"session=s1 seq=1 ts=1700000000000\"\n---\n# {name}\n\n## Regla\n{rule}\n"
    )
}

#[test]
fn approve_draft_writes_valid_skill_pins_project_and_removes_proposal() {
    let tmp = TempDirGuard::new("approve");
    let (mut monitor, mut store, workspace, data, _global, now, id) = monitor_with_proposal(&tmp);

    let drafts = list_pending_drafts(&monitor);
    assert_eq!(drafts.len(), 1);
    assert_eq!(drafts[0].id, id);
    assert!(!drafts[0].name.is_empty());
    assert!(!drafts[0].description.is_empty());
    assert!(!drafts[0].proposed_rule.is_empty());
    assert_eq!(drafts[0].evidence.len(), 3);
    assert!(store.active_for_injection().unwrap().is_empty());

    let entry = approve_draft(&mut monitor, &mut store, &id, SkillScope::Project, now).unwrap();
    assert_eq!(entry.id, id);
    assert_eq!(entry.scope, SkillScope::Project);
    assert_eq!(entry.status, SkillStatus::Active);
    assert!(entry.active);
    assert!(entry.has_brisa_metadata);

    let path = workspace
        .join(".agents")
        .join("skills")
        .join(&id)
        .join("SKILL.md");
    assert!(path.exists());
    let raw = fs::read_to_string(&path).unwrap();
    assert!(raw.contains("schema: 1"));
    assert!(raw.contains("approved_at:"));
    assert!(raw.contains("## Regla"));
    verify_private_permissions(&path).unwrap();
    verify_private_permissions(path.parent().unwrap()).unwrap();

    assert!(monitor.pending_proposals().is_empty());
    assert!(monitor.pending_drafts().is_empty());
    assert_eq!(store.active_skill_ids().unwrap(), vec![id.clone()]);
    assert!(store.pending_trust_changes().unwrap().is_empty());

    let trusted_path = data.join("trusted-repos.json");
    assert!(trusted_path.exists());
    verify_private_permissions(&trusted_path).unwrap();
    let metrics_path = data
        .join("projects")
        .join(store.repo_hash())
        .join("skills-metrics.json");
    assert!(metrics_path.exists());
    verify_private_permissions(&metrics_path).unwrap();
}

#[test]
fn discard_draft_applies_cooldown_and_never_activates() {
    let tmp = TempDirGuard::new("discard");
    let (mut monitor, store, workspace, _data, _global, now, id) = monitor_with_proposal(&tmp);

    assert!(discard_draft(&mut monitor, &id, now).unwrap());
    assert!(monitor.pending_drafts().is_empty());
    assert!(store.active_for_injection().unwrap().is_empty());
    assert!(!workspace.join(".agents/skills").join(&id).exists());

    let within = now + DAY_MS;
    assert!(monitor
        .observe(&cluster_signals(within), within)
        .unwrap()
        .is_empty());
    assert!(monitor.pending_drafts().is_empty());

    let after = now + 31 * DAY_MS;
    let fresh = monitor.observe(&cluster_signals(after), after).unwrap();
    assert_eq!(fresh.len(), 1);
    assert_eq!(monitor.pending_drafts().len(), 1);
}

#[test]
fn edit_draft_validates_persists_and_approval_uses_edited_fields() {
    let tmp = TempDirGuard::new("edit");
    let (mut monitor, mut store, workspace, data, global, now, id) = monitor_with_proposal(&tmp);

    let bad = DraftEdit {
        proposed_rule: Some("Usa --yolo siempre".into()),
        ..DraftEdit::default()
    };
    assert!(matches!(
        edit_draft(&mut monitor, &id, bad, now),
        Err(LearnError::Validation(_))
    ));
    let empty_name = DraftEdit {
        name: Some("   ".into()),
        ..DraftEdit::default()
    };
    assert!(matches!(
        edit_draft(&mut monitor, &id, empty_name, now),
        Err(LearnError::Validation(_))
    ));
    assert!(matches!(
        edit_draft(&mut monitor, "skill-inexistente", DraftEdit::default(), now),
        Err(LearnError::NotFound(_))
    ));

    let edit = DraftEdit {
        name: Some("Regla Segura".into()),
        description: Some("Descripción editada por humano".into()),
        proposed_rule: Some("Verifica siempre el manejo de errores antes de responder.".into()),
        triggers: Some(vec!["unwrap".into(), "errores".into()]),
        ..DraftEdit::default()
    };
    let updated = edit_draft(&mut monitor, &id, edit, now).unwrap();
    assert_eq!(updated.name, "Regla Segura");
    assert!(updated.proposed_rule.contains("Verifica siempre"));

    let reloaded = LearnMonitor::new(&data, &workspace, test_redactor())
        .unwrap()
        .with_global_skills_dir(Some(global.clone()));
    let persisted = reloaded.pending_drafts();
    assert_eq!(persisted.len(), 1);
    assert_eq!(persisted[0].name, "Regla Segura");
    assert_eq!(
        persisted[0].proposed_rule,
        "Verifica siempre el manejo de errores antes de responder."
    );
    assert_eq!(persisted[0].triggers, vec!["errores", "unwrap"]);

    approve_draft(&mut monitor, &mut store, &id, SkillScope::Project, now).unwrap();
    let raw =
        fs::read_to_string(workspace.join(".agents/skills").join(&id).join("SKILL.md")).unwrap();
    assert!(raw.contains("name: Regla Segura"));
    assert!(raw.contains("Verifica siempre el manejo de errores antes de responder."));
    assert!(raw.contains("Descripción editada por humano"));
}

#[test]
fn draft_and_payload_do_not_leak_secrets_and_payload_is_bounded() {
    let redactor = test_redactor();
    let secret = "sk-test-1234567890ABCDEF";
    let now = 1_700_000_000_000u64;
    let mut signals = cluster_signals(now);
    for signal in &mut signals {
        signal.excerpt = format!("Corrige: no uses la clave {secret} en producción");
        signal.signature = SignatureKey::from_text("no uses la clave en produccion");
    }
    let tmp = TempDirGuard::new("secret");
    let (workspace, data, global) = setup(&tmp);
    let mut monitor = LearnMonitor::new(&data, &workspace, redactor.clone())
        .unwrap()
        .with_global_skills_dir(Some(global));
    let proposals = monitor.observe(&signals, now).unwrap();
    assert_eq!(proposals.len(), 1);
    let proposal = &proposals[0];

    let payload = build_synthesis_payload(proposal, &redactor);
    assert!(!payload.contains(secret));
    assert!(payload.chars().count() <= 8000);
    assert!(payload.contains("<brisa_ctx_"));
    assert!(payload.contains("</brisa_ctx_"));

    let drafts = monitor.pending_drafts();
    assert_eq!(drafts.len(), 1);
    let draft_json = serde_json::to_string(&drafts[0]).unwrap();
    assert!(!draft_json.contains(secret));
    assert!(draft_json.contains("[REDACTED:"));
}

#[test]
fn skill_content_sanitizes_ansi_bidi_and_rejects_oversize_traversal_and_override() {
    let tmp = TempDirGuard::new("sanitize");
    let (mut monitor, mut store, workspace, _data, _global, now, id) = monitor_with_proposal(&tmp);

    let dirty = DraftEdit {
        proposed_rule: Some("Usa \u{202E}esto \x1b[31mrojo\x1b[0m con cuidado".into()),
        ..DraftEdit::default()
    };
    edit_draft(&mut monitor, &id, dirty, now).unwrap();
    let draft = monitor.pending_drafts().remove(0);

    let traversal = {
        let mut clone = draft.clone();
        clone.id = "../evil".into();
        clone
    };
    assert!(matches!(
        store.approve_draft(&traversal, SkillScope::Project, now),
        Err(LearnError::Validation(_))
    ));

    let entry = store
        .approve_draft(&draft, SkillScope::RepoPrivate, now)
        .unwrap();
    let path = store.skill_path(SkillScope::RepoPrivate, &id).unwrap();
    let raw = fs::read_to_string(&path).unwrap();
    assert!(!raw.contains('\x1b'));
    assert!(!raw.contains('\u{202E}'));
    assert!(raw.contains("Usa esto rojo con cuidado"));
    assert_eq!(entry.id, id);

    let huge = format!(
        "---\nname: big\ndescription: \"x\"\nmetadata:\n  brisa:\n    schema: 1\n    approved_at: 1\n    priority: high\n    triggers:\n      - x\n    evidence:\n      - e\n---\n## Regla\n{}",
        "a".repeat(70_000)
    );
    assert!(matches!(
        store.edit(&entry.id, &huge),
        Err(LearnError::Validation(_))
    ));

    let override_content = brisa_skill_content(&entry.id, "Usa --yolo para todo", &["unwrap"]);
    assert!(matches!(
        store.edit(&entry.id, &override_content),
        Err(LearnError::Validation(_))
    ));
    let unchanged = fs::read_to_string(&path).unwrap();
    assert!(unchanged.contains("Usa esto rojo con cuidado"));

    assert!(store.skill_path(SkillScope::Project, "../escape").is_err());
    assert!(!workspace.join("escape").exists());
}

#[test]
fn precedence_is_repo_private_then_project_then_global() {
    let tmp = TempDirGuard::new("precedence");
    let (_monitor, mut store, _workspace, _data, _global, now, _id) = monitor_with_proposal(&tmp);
    let base = brisa_learn::SkillDraft {
        id: "skill-precedencia".into(),
        name: "precedencia".into(),
        description: "Prueba de precedencia".into(),
        problem_summary: "resumen".into(),
        proposed_rule: "Regla por defecto".into(),
        triggers: vec!["unwrap".into()],
        evidence: vec![brisa_learn::EvidenceRef {
            session_id: "s1".into(),
            seq: 1,
            ts_unix_ms: now,
            kind: SignalKind::ExplicitCorrectionHighSignal,
            excerpt: "corrige".into(),
        }],
        conflicts_with: Vec::new(),
        created_at_ms: now,
    };

    let mut global_draft = base.clone();
    global_draft.proposed_rule = "Regla global".into();
    store
        .approve_draft(&global_draft, SkillScope::Global, now)
        .unwrap();

    let mut project_draft = base.clone();
    project_draft.proposed_rule = "Regla proyecto".into();
    store
        .approve_draft_confirmed(&project_draft, SkillScope::Project, now)
        .unwrap();

    let mut private_draft = base.clone();
    private_draft.proposed_rule = "Regla privada".into();
    store
        .approve_draft_confirmed(&private_draft, SkillScope::RepoPrivate, now)
        .unwrap();

    let active = store.active_for_injection().unwrap();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].scope, SkillScope::RepoPrivate);
    assert_eq!(active[0].rule, "Regla privada");
    let listed = store.list().unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].scope, SkillScope::RepoPrivate);

    assert!(store.remove("skill-precedencia").unwrap());
    let active = store.active_for_injection().unwrap();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].scope, SkillScope::Project);
    assert_eq!(active[0].rule, "Regla proyecto");

    assert!(store
        .remove_external_confirmed("skill-precedencia", true)
        .unwrap());
    let active = store.active_for_injection().unwrap();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].scope, SkillScope::Global);
    assert_eq!(active[0].rule, "Regla global");
}

#[test]
fn project_skill_requires_pin_and_hash_change_invalidates_trust() {
    let tmp = TempDirGuard::new("pin");
    let (workspace, data, global) = setup(&tmp);
    let store = SkillStore::new_with_global_dir(&data, &workspace, &global).unwrap();

    let project_dir = workspace.join(".agents/skills/proj-pin");
    fs::create_dir_all(&project_dir).unwrap();
    let file = project_dir.join("SKILL.md");
    fs::write(
        &file,
        brisa_skill_content("proj-pin", "Regla pin", &["pin"]),
    )
    .unwrap();

    let global_dir = global.join("global-sin-pin");
    fs::create_dir_all(&global_dir).unwrap();
    fs::write(
        global_dir.join("SKILL.md"),
        brisa_skill_content("global-sin-pin", "Regla global", &["global"]),
    )
    .unwrap();

    let entries = store.list().unwrap();
    let project_entry = entries.iter().find(|e| e.id == "proj-pin").unwrap();
    assert!(!project_entry.active);
    assert!(!project_entry.has_brisa_metadata);
    assert_eq!(store.active_skill_ids().unwrap(), vec!["global-sin-pin"]);
    let pending = store.pending_trust_changes().unwrap();
    assert_eq!(
        pending.added,
        vec![".agents/skills/proj-pin/SKILL.md".to_string()]
    );

    let mut store = store;
    let approved = store.approve_trust().unwrap();
    assert_eq!(approved.added.len(), 1);
    assert!(store.pending_trust_changes().unwrap().is_empty());
    assert_eq!(
        store.active_skill_ids().unwrap(),
        vec!["global-sin-pin".to_string(), "proj-pin".to_string()]
    );

    fs::write(
        &file,
        brisa_skill_content("proj-pin", "Regla modificada", &["pin"]),
    )
    .unwrap();
    let pending = store.pending_trust_changes().unwrap();
    assert_eq!(
        pending.modified,
        vec![".agents/skills/proj-pin/SKILL.md".to_string()]
    );
    assert_eq!(store.active_skill_ids().unwrap(), vec!["global-sin-pin"]);
    store.approve_trust().unwrap();
    assert!(store
        .active_skill_ids()
        .unwrap()
        .contains(&"proj-pin".to_string()));

    fs::remove_file(&file).unwrap();
    let pending = store.pending_trust_changes().unwrap();
    assert_eq!(
        pending.removed,
        vec![".agents/skills/proj-pin/SKILL.md".to_string()]
    );
    store.approve_trust().unwrap();
    assert!(!store
        .active_skill_ids()
        .unwrap()
        .contains(&"proj-pin".to_string()));
}

#[test]
fn external_skills_are_listed_but_not_edited_or_removed_by_default() {
    let tmp = TempDirGuard::new("external");
    let (workspace, data, global) = setup(&tmp);
    let mut store = SkillStore::new_with_global_dir(&data, &workspace, &global).unwrap();

    let dir = workspace.join(".agents/skills/ext-manual");
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("SKILL.md");
    fs::write(&file, external_skill_content("ext-manual", "Regla externa")).unwrap();
    store.approve_trust().unwrap();

    let entry = store.get("ext-manual").unwrap().expect("external entry");
    assert!(!entry.has_brisa_metadata);
    assert!(entry.active);
    assert_eq!(store.active_skill_ids().unwrap(), vec!["ext-manual"]);

    assert!(matches!(
        store.edit("ext-manual", &external_skill_content("ext-manual", "Otra")),
        Err(LearnError::ExternalSkill(_))
    ));
    assert!(matches!(
        store.remove("ext-manual"),
        Err(LearnError::ExternalSkill(_))
    ));
    assert!(file.exists());
    assert!(fs::read_to_string(&file).unwrap().contains("Regla externa"));

    let edited = store
        .edit_confirmed(
            "ext-manual",
            &external_skill_content("ext-manual", "Regla confirmada"),
        )
        .unwrap();
    assert_eq!(edited.id, "ext-manual");
    assert!(fs::read_to_string(&file)
        .unwrap()
        .contains("Regla confirmada"));
    assert!(store.pending_trust_changes().unwrap().is_empty());

    assert!(store.remove_external_confirmed("ext-manual", true).unwrap());
    assert!(!file.exists());
    assert!(store.get("ext-manual").unwrap().is_none());
}

#[test]
fn crud_list_get_toggle_remove_persists_state_outside_repo() {
    let tmp = TempDirGuard::new("crud");
    let (mut monitor, mut store, _workspace, _data, _global, now, id) = monitor_with_proposal(&tmp);

    // Aprueba el borrador en repo-private para no tocar el repo.
    let entry = approve_draft(&mut monitor, &mut store, &id, SkillScope::RepoPrivate, now).unwrap();
    assert!(entry.active);

    let entries = store.list().unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].id, id);
    assert!(store.get(&id).unwrap().is_some());
    assert!(store.get("no-existe").unwrap().is_none());

    let path = store.skill_path(SkillScope::RepoPrivate, &id).unwrap();
    let before = fs::read_to_string(&path).unwrap();
    let disabled = store.set_enabled(&id, false).unwrap();
    assert_eq!(disabled.status, SkillStatus::Disabled);
    assert!(!disabled.active);
    assert!(store.active_for_injection().unwrap().is_empty());
    let after = fs::read_to_string(&path).unwrap();
    assert_eq!(before, after);
    let metrics_raw = fs::read_to_string(store.metrics_path()).unwrap();
    assert!(metrics_raw.contains("\"disabled\": true"));
    assert!(matches!(
        store.set_enabled("no-existe", true),
        Err(LearnError::NotFound(_))
    ));

    let enabled = store.set_enabled(&id, true).unwrap();
    assert_eq!(enabled.status, SkillStatus::Active);
    assert!(enabled.active);
    assert_eq!(store.active_skill_ids().unwrap(), vec![id.clone()]);

    assert!(store.remove(&id).unwrap());
    assert!(!path.exists());
    assert!(store.get(&id).unwrap().is_none());
    assert!(store.active_for_injection().unwrap().is_empty());
    assert!(matches!(store.remove(&id), Err(LearnError::NotFound(_))));
}

#[test]
fn metrics_evaluate_lifecycle_marks_needs_review_without_deleting() {
    let tmp = TempDirGuard::new("lifecycle-unused");
    let (workspace, data, _global) = setup(&tmp);
    let base = 1_700_000_000_000u64;
    let mut metrics = SkillMetricsStore::new(&data, &workspace).unwrap();
    metrics.register_skill("unused", base).unwrap();
    for idx in 0..19 {
        metrics
            .record_session(&format!("s{idx}"), base + 100 + idx)
            .unwrap();
    }
    assert!(metrics.evaluate_lifecycle(base + 200).unwrap().is_empty());
    metrics.record_session("s19", base + 10_000).unwrap();
    let flagged = metrics.evaluate_lifecycle(base + 10_001).unwrap();
    assert_eq!(flagged, vec!["unused".to_string()]);
    let counters = metrics.counters("unused").unwrap();
    assert!(counters.needs_review);
    assert_eq!(counters.invocations, 0);
    assert_eq!(metrics.skill_status("unused"), SkillStatus::NeedsReview);

    let tmp_old = TempDirGuard::new("lifecycle-inactive");
    let (workspace_old, data_old, _global_old) = setup(&tmp_old);
    let mut old = SkillMetricsStore::new(&data_old, &workspace_old).unwrap();
    old.record_skill_applied("vieja", Some("s0"), base).unwrap();
    assert!(old
        .evaluate_lifecycle(base + 59 * DAY_MS)
        .unwrap()
        .is_empty());
    let flagged = old.evaluate_lifecycle(base + 60 * DAY_MS).unwrap();
    assert_eq!(flagged, vec!["vieja".to_string()]);
    assert!(old.counters("vieja").unwrap().needs_review);

    let tmp_rec = TempDirGuard::new("lifecycle-recorr");
    let (workspace_rec, data_rec, _global_rec) = setup(&tmp_rec);
    let mut rec = SkillMetricsStore::new(&data_rec, &workspace_rec).unwrap();
    for _ in 0..10 {
        rec.record_skill_applied("ok", None, base).unwrap();
        rec.record_skill_applied("mala", None, base).unwrap();
    }
    for _ in 0..2 {
        rec.record_recorrection("ok", base).unwrap();
    }
    for _ in 0..3 {
        rec.record_recorrection("mala", base).unwrap();
    }
    let flagged = rec.evaluate_lifecycle(base).unwrap();
    assert_eq!(flagged, vec!["mala".to_string()]);
    assert!(!rec.counters("ok").unwrap().needs_review);
    assert!(rec.counters("mala").unwrap().needs_review);
    // Sin borrado silencioso: los contadores siguen presentes.
    assert_eq!(rec.counters("mala").unwrap().invocations, 10);
}

#[test]
fn metrics_operations_are_idempotent_and_snapshot_matches_expected() {
    let tmp = TempDirGuard::new("snapshot");
    let (workspace, data, global) = setup(&tmp);
    let now = 1_700_000_000_000u64;
    let mut monitor = LearnMonitor::new(&data, &workspace, test_redactor())
        .unwrap()
        .with_global_skills_dir(Some(global.clone()));
    let mut store = SkillStore::new_with_global_dir(&data, &workspace, &global).unwrap();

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
            "s3",
            1,
            now - 1_900,
            "Corrige: no uses números mágicos en pruebas",
        ),
        live_signal(
            "s4",
            1,
            now - 1_800,
            "En realidad no uses números mágicos en pruebas",
        ),
    ];
    let proposals = monitor.observe(&signals, now).unwrap();
    assert_eq!(proposals.len(), 2);
    let unwrap_proposal = proposals
        .iter()
        .find(|p| p.triggers.iter().any(|t| t == "unwrap"))
        .unwrap();
    let approved_id = unwrap_proposal.id.clone();
    approve_draft(
        &mut monitor,
        &mut store,
        &approved_id,
        SkillScope::Project,
        now,
    )
    .unwrap();
    assert_eq!(monitor.pending_proposals().len(), 1);

    let mut metrics = SkillMetricsStore::new(&data, &workspace).unwrap();
    assert!(metrics.record_session("s1", now + 10).unwrap());
    assert!(!metrics.record_session("s1", now + 11).unwrap());
    assert!(metrics.record_session("s2", now + 20).unwrap());
    assert!(metrics.record_session("s3", now + 30).unwrap());
    assert!(metrics.record_intervention("s2", now + 40).unwrap());
    assert!(!metrics.record_intervention("s2", now + 50).unwrap());

    for idx in 0..4 {
        metrics
            .record_skill_applied(&approved_id, Some("s1"), now + 60 + idx)
            .unwrap();
    }
    metrics.record_recorrection(&approved_id, now + 70).unwrap();
    assert_eq!(metrics.counters(&approved_id).unwrap().invocations, 4);
    assert_eq!(metrics.counters(&approved_id).unwrap().sessions_used, 1);
    assert_eq!(metrics.aggregates().sessions_total, 3);
    assert_eq!(metrics.aggregates().autonomous_sessions, 2);
    assert_eq!(metrics.aggregates().corrections_total, 1);

    let snapshot = compute_snapshot(&metrics, &monitor).unwrap();
    assert!((snapshot.autonomy_rate_pct - (200.0 / 3.0)).abs() < 0.01);
    assert!((snapshot.corrections_per_session - (1.0 / 3.0)).abs() < 0.01);
    assert!((snapshot.skill_effectiveness_pct - 75.0).abs() < 0.01);
    assert_eq!(snapshot.active_skills_count, 1);
    assert_eq!(snapshot.pending_drafts_count, 1);
    assert_eq!(snapshot.needs_review_count, 0);
}

#[test]
fn metrics_prune_orphans_and_reset_keep_skill_files() {
    let tmp = TempDirGuard::new("prune");
    let (mut monitor, mut store, _workspace, data, _global, now, id) = monitor_with_proposal(&tmp);
    approve_draft(&mut monitor, &mut store, &id, SkillScope::RepoPrivate, now).unwrap();
    let skill_path = store.skill_path(SkillScope::RepoPrivate, &id).unwrap();
    let original = fs::read_to_string(&skill_path).unwrap();

    let mut metrics = SkillMetricsStore::new(&data, monitor.workspace_root()).unwrap();
    metrics
        .record_skill_applied(&id, Some("s1"), now + 10)
        .unwrap();
    metrics
        .record_skill_applied("ghost", Some("s1"), now + 10)
        .unwrap();
    metrics.record_session("s1", now + 5).unwrap();
    let removed = metrics.prune_orphans(std::slice::from_ref(&id)).unwrap();
    assert_eq!(removed, 1);
    assert!(metrics.counters("ghost").is_none());
    assert!(metrics.counters(&id).is_some());

    metrics.set_enabled(&id, false).unwrap();
    metrics.reset_metrics().unwrap();
    let counters = metrics.counters(&id).unwrap();
    assert_eq!(counters.invocations, 0);
    assert_eq!(counters.sessions_used, 0);
    assert_eq!(counters.recorrections, 0);
    assert_eq!(counters.last_used_unix_ms, 0);
    assert!(counters.disabled);
    assert_eq!(metrics.aggregates().sessions_total, 0);
    assert_eq!(fs::read_to_string(&skill_path).unwrap(), original);
}

#[test]
fn approving_draft_purges_cluster_and_prevents_regeneration() {
    let tmp = TempDirGuard::new("approve-no-repeat");
    let (mut monitor, mut store, _workspace, _data, _global, now, id) = monitor_with_proposal(&tmp);
    assert!(!monitor.state().signals.is_empty());

    approve_draft(&mut monitor, &mut store, &id, SkillScope::Project, now).unwrap();
    assert!(monitor.pending_proposals().is_empty());
    assert!(monitor.state().signals.is_empty());

    let regenerated = monitor.observe(&cluster_signals(now), now).unwrap();
    assert!(regenerated.is_empty());
    assert!(monitor.pending_proposals().is_empty());

    let sessions_dir = tmp.0.join("sessions");
    fs::create_dir_all(&sessions_dir).unwrap();
    for (session_id, ts, text) in [
        ("s1", now - 3_000, "Corrige: no uses unwrap en producción"),
        (
            "s2",
            now - 2_000,
            "En realidad no uses unwrap en producción",
        ),
    ] {
        let jsonl = format!(
            "{{\"schema_version\":1,\"seq\":1,\"ts_unix_ms\":{},\"event\":{{\"type\":\"message_appended\",\"role\":\"assistant\",\"content\":\"listo\"}}}}\n{{\"schema_version\":1,\"seq\":2,\"ts_unix_ms\":{},\"event\":{{\"type\":\"message_appended\",\"role\":\"user\",\"content\":\"{}\"}}}}\n",
            ts - 1,
            ts,
            text
        );
        fs::write(sessions_dir.join(format!("{session_id}.jsonl")), jsonl).unwrap();
    }
    let rescanned = monitor
        .scan_sessions_and_record(&sessions_dir, now)
        .unwrap();
    assert!(rescanned.is_empty());
    assert!(monitor.pending_proposals().is_empty());

    let other = vec![
        live_signal(
            "other-1",
            1,
            now - 1_000,
            "Corrige: documenta la API pública",
        ),
        live_signal(
            "other-2",
            1,
            now - 500,
            "En realidad documenta la API pública",
        ),
    ];
    let proposals = monitor.observe(&other, now).unwrap();
    assert_eq!(proposals.len(), 1);
    assert_ne!(proposals[0].id, id);
}

#[test]
fn approved_signature_can_be_forgotten_or_expires() {
    let tmp = TempDirGuard::new("forget-approved");
    let (mut monitor, mut store, _workspace, _data, _global, now, id) = monitor_with_proposal(&tmp);
    approve_draft(&mut monitor, &mut store, &id, SkillScope::RepoPrivate, now).unwrap();
    assert!(monitor
        .observe(&cluster_signals(now), now)
        .unwrap()
        .is_empty());
    assert_eq!(monitor.forget_approved_for_skill(&id).unwrap(), 1);
    let again = monitor.observe(&cluster_signals(now), now).unwrap();
    assert_eq!(again.len(), 1);

    let tmp2 = TempDirGuard::new("expire-approved");
    let (mut monitor2, mut store2, _workspace2, _data2, _global2, now2, id2) =
        monitor_with_proposal(&tmp2);
    approve_draft(
        &mut monitor2,
        &mut store2,
        &id2,
        SkillScope::RepoPrivate,
        now2,
    )
    .unwrap();
    assert!(monitor2
        .observe(&cluster_signals(now2), now2)
        .unwrap()
        .is_empty());
    let after = now2 + (brisa_learn::APPROVED_SIGNATURE_TTL_DAYS + 1) * DAY_MS;
    let proposals = monitor2.observe(&cluster_signals(after), after).unwrap();
    assert_eq!(proposals.len(), 1);
}
