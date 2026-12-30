use brisa_core::platform::{ensure_private_dir, verify_private_permissions};
use brisa_learn::{
    check_drift, compute_verify_tree_hash, parse_verify_skill, parse_verify_skill_dir,
    pin_verify_skill, run_doctor, run_isolated_command, run_verify_command, validate_proof_bar,
    verify_maintain, verify_skill_pin, DriftReport, LearnError, SkillStore,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "brisa-learn-w3-{prefix}-{}-{}",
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

const VALID_SKILL_MD: &str = r#"---
name: verify-web
description: "Verificación E2E del flujo web"
metadata:
  brisa:
    schema: 1
    approved_at: 1700000000000
    priority: high
    triggers:
      - verify
      - web
    evidence:
      - "session=s1 seq=1 ts=1700000000000"
    doctor: "printf ok"
---
# verify-web
## Regla
Ejecuta doctor antes de verificar y usa esperas por estado observable.
"#;

const VALID_FEATURE_MD: &str = r#"# Login
## Sub-features
- Inicio de sesión con credenciales válidas.
## Ruta de usuario
- Abre `/login` y envía credenciales; archivo `src/app.rs`.
## Comandos de driver
- `curl http://127.0.0.1:8080/login`
- `wait-settle logged_in`
- `assert cookie persisted`
## Gotchas / qué suele mentir
- El formulario muestra éxito aunque la cookie no se persiste.
"#;

fn write_verify_fixture(workspace: &Path, id: &str) -> PathBuf {
    let skill_dir = workspace.join(".agents").join("skills").join(id);
    let features_dir = skill_dir.join("references").join("features");
    fs::create_dir_all(&features_dir).unwrap();
    fs::create_dir_all(workspace.join("src")).unwrap();
    fs::write(workspace.join("src").join("app.rs"), "fn main() {}\n").unwrap();
    fs::write(skill_dir.join("SKILL.md"), VALID_SKILL_MD).unwrap();
    fs::write(
        features_dir.join("README.md"),
        "# Mapa de features\n1. `login.md`\n",
    )
    .unwrap();
    fs::write(features_dir.join("login.md"), VALID_FEATURE_MD).unwrap();
    fs::write(
        skill_dir
            .join("references")
            .join("multi-surface-journeys.md"),
        "# Journeys\n- Web y CLI comparten sesión.\n",
    )
    .unwrap();
    skill_dir
}

#[test]
fn parses_valid_verify_skill_and_runs_doctor_isolated() {
    let tmp = TempDirGuard::new("valid");
    let workspace = tmp.0.join("workspace");
    let skill_dir = write_verify_fixture(&workspace, "verify-web");
    let skill = parse_verify_skill(&workspace, "verify-web").expect("valid verify skill");
    assert_eq!(skill.id, "verify-web");
    assert_eq!(skill.doctor, "printf ok");
    assert_eq!(skill.features_order, vec!["login.md"]);
    assert_eq!(skill.tree_hash.len(), 64);

    let parsed = parse_verify_skill_dir(&skill_dir).expect("parse by dir");
    assert_eq!(parsed, skill);

    let out = run_doctor(&skill, &workspace, Duration::from_secs(5)).expect("doctor");
    assert!(out.success, "stderr={}", out.stderr);
    assert_eq!(out.stdout.trim(), "ok");
}

#[test]
fn rejects_verify_skill_without_doctor_readme_features_sections_or_size() {
    let tmp = TempDirGuard::new("invalid");
    let workspace = tmp.0.join("workspace");
    let skill_dir = write_verify_fixture(&workspace, "verify-web");

    let no_doctor = VALID_SKILL_MD.replace("    doctor: \"printf ok\"\n", "");
    fs::write(skill_dir.join("SKILL.md"), no_doctor).unwrap();
    assert!(matches!(
        parse_verify_skill_dir(&skill_dir),
        Err(LearnError::Validation(_))
    ));

    fs::write(skill_dir.join("SKILL.md"), VALID_SKILL_MD).unwrap();
    fs::remove_file(
        skill_dir
            .join("references")
            .join("features")
            .join("README.md"),
    )
    .unwrap();
    assert!(parse_verify_skill_dir(&skill_dir).is_err());

    fs::write(
        skill_dir
            .join("references")
            .join("features")
            .join("README.md"),
        "- `login.md`\n",
    )
    .unwrap();
    fs::remove_file(
        skill_dir
            .join("references")
            .join("features")
            .join("login.md"),
    )
    .unwrap();
    assert!(parse_verify_skill_dir(&skill_dir).is_err());

    fs::write(
        skill_dir.join("references").join("features").join("login.md"),
        "# Login\n## Sub-features\n- Login\n## Ruta de usuario\n- `/login`\n## Comandos de driver\n- `curl http://x` `wait-settle ok`\n",
    )
    .unwrap();
    assert!(parse_verify_skill_dir(&skill_dir).is_err());

    fs::write(
        skill_dir
            .join("references")
            .join("features")
            .join("login.md"),
        VALID_FEATURE_MD,
    )
    .unwrap();
    let big = format!("{VALID_SKILL_MD}\n{}", "x".repeat(64 * 1024));
    fs::write(skill_dir.join("SKILL.md"), big).unwrap();
    assert!(parse_verify_skill_dir(&skill_dir).is_err());

    let tmp2 = TempDirGuard::new("invalid-id");
    let workspace2 = tmp2.0.join("workspace");
    write_verify_fixture(&workspace2, "verify-web");
    assert!(parse_verify_skill(&workspace2, "not-verify").is_err());
}

#[test]
fn proof_bar_rejects_fixed_sleep_and_internal_eval() {
    assert!(validate_proof_bar("sleep 5 && curl http://localhost/health").is_err());
    assert!(validate_proof_bar("eval internalHandler(); wait-settle; assert ok").is_err());
    assert!(validate_proof_bar("wait-settle logged_in && assert cookie persisted").is_ok());
    assert!(validate_proof_bar("curl http://localhost/health").is_err());

    let tmp = TempDirGuard::new("proof");
    let workspace = tmp.0.join("workspace");
    let skill_dir = write_verify_fixture(&workspace, "verify-web");
    let feature_path = skill_dir
        .join("references")
        .join("features")
        .join("login.md");
    let with_sleep = VALID_FEATURE_MD.replace(
        "- `wait-settle logged_in`",
        "- `sleep 2`\n- `wait-settle logged_in`",
    );
    fs::write(&feature_path, with_sleep).unwrap();
    assert!(parse_verify_skill_dir(&skill_dir).is_err());

    let with_eval = VALID_FEATURE_MD.replace(
        "- `wait-settle logged_in`",
        "- `eval internalHandler()`\n- `wait-settle logged_in`",
    );
    fs::write(&feature_path, with_eval).unwrap();
    assert!(parse_verify_skill_dir(&skill_dir).is_err());
}

#[test]
fn isolated_subprocess_clears_env_times_out_and_bounds_output() {
    let tmp = TempDirGuard::new("proc");
    let workspace = tmp.0.join("workspace");
    fs::create_dir_all(&workspace).unwrap();
    std::env::set_var("BRISA_WAVE3_LEAK_VAR", "leaked-secret");

    let out = run_isolated_command(
        "sh",
        &[
            "-c".to_string(),
            "printf %s \"${BRISA_WAVE3_LEAK_VAR:-}\"".to_string(),
        ],
        &workspace,
        Duration::from_secs(5),
        1024,
    )
    .expect("subprocess");
    assert!(out.success);
    assert_eq!(out.stdout, "");

    let timed = run_verify_command("sleep 2", &workspace, Duration::from_millis(50), 1024)
        .expect("timeout run");
    assert!(timed.timed_out);
    assert!(!timed.success);

    let bounded = run_verify_command("printf 1234567890", &workspace, Duration::from_secs(5), 4)
        .expect("bounded run");
    assert!(bounded.success);
    assert!(bounded.truncated);
    assert_eq!(bounded.stdout, "1234");
}

#[test]
fn pin_hashes_tree_and_change_invalidates_trust() {
    let tmp = TempDirGuard::new("pin");
    let workspace = tmp.0.join("workspace");
    let data = tmp.0.join("data");
    let global = tmp.0.join("global");
    ensure_private_dir(&data).unwrap();
    fs::create_dir_all(&global).unwrap();
    let skill_dir = write_verify_fixture(&workspace, "verify-web");
    let mut store = SkillStore::new_with_global_dir(&data, &workspace, &global).unwrap();

    let hash = pin_verify_skill(&mut store, &skill_dir).expect("pin");
    assert_eq!(hash, compute_verify_tree_hash(&skill_dir).unwrap());
    assert!(verify_skill_pin(&store, &skill_dir).unwrap());
    verify_private_permissions(&store.trusted_repos_path()).unwrap();
    assert!(store
        .list()
        .unwrap()
        .iter()
        .any(|entry| entry.id == "verify-web" && entry.active));

    fs::write(
        skill_dir
            .join("references")
            .join("features")
            .join("login.md"),
        format!("{VALID_FEATURE_MD}\n- nueva nota\n"),
    )
    .unwrap();
    let changed = compute_verify_tree_hash(&skill_dir).unwrap();
    assert_ne!(hash, changed);
    assert!(!verify_skill_pin(&store, &skill_dir).unwrap());
    assert!(store
        .list()
        .unwrap()
        .iter()
        .any(|entry| entry.id == "verify-web" && !entry.active));
}

#[test]
fn verify_maintain_reports_drift_missing_obsolete_and_invalid_commands() {
    let tmp = TempDirGuard::new("drift");
    let workspace = tmp.0.join("workspace");
    let skill_dir = write_verify_fixture(&workspace, "verify-web");

    let clean: DriftReport = verify_maintain(&workspace, &skill_dir).expect("clean drift");
    assert!(clean.is_clean(), "{clean:?}");

    fs::remove_file(workspace.join("src").join("app.rs")).unwrap();
    let report = check_drift(&workspace, &skill_dir).expect("drift report");
    assert!(report.missing_paths.contains(&"src/app.rs".to_string()));
    assert!(report.obsolete_features.contains(&"login.md".to_string()));

    fs::write(workspace.join("src").join("app.rs"), "fn main() {}\n").unwrap();
    let extra = skill_dir
        .join("references")
        .join("features")
        .join("extra.md");
    fs::write(&extra, VALID_FEATURE_MD).unwrap();
    let report = check_drift(&workspace, &skill_dir).expect("unlisted drift");
    assert!(report.obsolete_features.contains(&"extra.md".to_string()));
    fs::remove_file(&extra).unwrap();

    let feature_path = skill_dir
        .join("references")
        .join("features")
        .join("login.md");
    let invalid = VALID_FEATURE_MD.replace(
        "- `assert cookie persisted`",
        "- `./scripts/missing.sh`\n- `assert cookie persisted`",
    );
    fs::write(&feature_path, invalid).unwrap();
    let report = check_drift(&workspace, &skill_dir).expect("invalid command drift");
    assert!(report
        .invalid_commands
        .iter()
        .any(|item| item.contains("./scripts/missing.sh")));

    fs::remove_file(&feature_path).unwrap();
    let report = check_drift(&workspace, &skill_dir).expect("missing feature drift");
    assert!(report.missing_features.contains(&"login.md".to_string()));
}

#[test]
fn remove_verify_skill_clears_tree_pin_and_absent_tree_pin_is_ok() {
    let tmp = TempDirGuard::new("remove-pin");
    let workspace = tmp.0.join("workspace");
    let data = tmp.0.join("data");
    let global = tmp.0.join("global");
    ensure_private_dir(&data).unwrap();
    fs::create_dir_all(&global).unwrap();
    let skill_dir = write_verify_fixture(&workspace, "verify-web");
    let mut store = SkillStore::new_with_global_dir(&data, &workspace, &global).unwrap();
    let hash = pin_verify_skill(&mut store, &skill_dir).unwrap();
    assert_eq!(store.pinned_verify_tree("verify-web").unwrap(), Some(hash));
    let trusted_path = store.trusted_repos_path();
    assert!(fs::read_to_string(&trusted_path)
        .unwrap()
        .contains("verify-web/tree"));

    assert!(store.remove_external_confirmed("verify-web", true).unwrap());
    assert_eq!(store.pinned_verify_tree("verify-web").unwrap(), None);
    let raw = fs::read_to_string(&trusted_path).unwrap();
    assert!(!raw.contains("verify-web/tree"));
    assert!(!raw.contains("verify-web/SKILL.md"));

    let workspace2 = tmp.0.join("workspace2");
    let data2 = tmp.0.join("data2");
    let global2 = tmp.0.join("global2");
    ensure_private_dir(&data2).unwrap();
    fs::create_dir_all(&global2).unwrap();
    write_verify_fixture(&workspace2, "verify-web");
    let mut store2 = SkillStore::new_with_global_dir(&data2, &workspace2, &global2).unwrap();
    assert!(store2
        .remove_external_confirmed("verify-web", true)
        .unwrap());
    assert_eq!(store2.pinned_verify_tree("verify-web").unwrap(), None);
}

#[cfg(unix)]
#[test]
fn verify_rejects_symlinks_in_tree_and_enforces_limits() {
    use std::os::unix::fs::symlink;
    use std::time::Instant;

    let tmp = TempDirGuard::new("verify-symlinks-limits");
    let workspace = tmp.0.join("workspace");
    let skill_dir = write_verify_fixture(&workspace, "verify-web");
    let external = tmp.0.join("external");
    fs::create_dir_all(&external).unwrap();
    fs::write(external.join("login.md"), VALID_FEATURE_MD).unwrap();
    fs::write(external.join("journeys.md"), "# Journeys\n- x\n").unwrap();

    let references = skill_dir.join("references");
    let moved = tmp.0.join("moved-references");
    fs::rename(&references, &moved).unwrap();
    symlink(&moved, &references).unwrap();
    assert!(parse_verify_skill_dir(&skill_dir).is_err());
    fs::remove_file(&references).unwrap();
    fs::rename(&moved, &references).unwrap();

    let features = references.join("features");
    let moved_features = tmp.0.join("moved-features");
    fs::rename(&features, &moved_features).unwrap();
    symlink(&moved_features, &features).unwrap();
    assert!(parse_verify_skill_dir(&skill_dir).is_err());
    fs::remove_file(&features).unwrap();
    fs::rename(&moved_features, &features).unwrap();

    let journeys = references.join("multi-surface-journeys.md");
    let moved_journeys = tmp.0.join("moved-journeys.md");
    fs::rename(&journeys, &moved_journeys).unwrap();
    symlink(&moved_journeys, &journeys).unwrap();
    assert!(parse_verify_skill_dir(&skill_dir).is_err());
    fs::remove_file(&journeys).unwrap();
    fs::rename(&moved_journeys, &journeys).unwrap();

    let feature_path = features.join("login.md");
    let saved = fs::read(&feature_path).unwrap();
    fs::write(
        &feature_path,
        vec![b'x'; brisa_learn::MAX_VERIFY_FILE_BYTES + 1],
    )
    .unwrap();
    assert!(parse_verify_skill_dir(&skill_dir).is_err());
    fs::write(&feature_path, &saved).unwrap();

    let mut deep = references.join("deep");
    for idx in 0..12 {
        deep = deep.join(format!("d{idx}"));
    }
    fs::create_dir_all(&deep).unwrap();
    fs::write(deep.join("file.md"), "x").unwrap();
    assert!(brisa_learn::compute_verify_tree_hash(&skill_dir).is_err());
    fs::remove_dir_all(references.join("deep")).unwrap();

    let extra_dir = references.join("many");
    fs::create_dir_all(&extra_dir).unwrap();
    for idx in 0..260 {
        fs::write(extra_dir.join(format!("f{idx}.md")), "x").unwrap();
    }
    assert!(brisa_learn::compute_verify_tree_hash(&skill_dir).is_err());
    fs::remove_dir_all(&extra_dir).unwrap();

    let skill_dir2 = write_verify_fixture(&tmp.0.join("workspace2"), "verify-web");
    let feature2 = skill_dir2.join("references/features/login.md");
    let with_comments = VALID_FEATURE_MD.replace(
        "## Comandos de driver\n- `curl http://127.0.0.1:8080/login`\n- `wait-settle logged_in`\n- `assert cookie persisted`",
        "## Comandos de driver\n# wait-settle assert\n- `curl http://127.0.0.1:8080/login`",
    );
    fs::write(&feature2, with_comments).unwrap();
    assert!(parse_verify_skill_dir(&skill_dir2).is_err());

    let doctor_sleep = VALID_SKILL_MD.replace("doctor: \"printf ok\"", "doctor: \"sleep 5\"");
    let skill3 = write_verify_fixture(&tmp.0.join("workspace3"), "verify-web");
    fs::write(skill3.join("SKILL.md"), doctor_sleep).unwrap();
    assert!(parse_verify_skill_dir(&skill3).is_err());

    // Subproceso con nieto que hereda stdout no debe colgar más allá del timeout.
    let start = Instant::now();
    let out = brisa_learn::run_verify_command(
        "sh -c 'sleep 999 & wait'",
        &workspace,
        Duration::from_millis(50),
        1024,
    )
    .expect("timeout run");
    assert!(out.timed_out);
    assert!(start.elapsed() < Duration::from_secs(2));

    let start = Instant::now();
    let _ = brisa_learn::run_verify_command(
        "sh -c 'sleep 999 &'",
        &workspace,
        Duration::from_millis(100),
        1024,
    )
    .expect("orphan pipe run");
    assert!(start.elapsed() < Duration::from_secs(2));
}

#[test]
fn scan_ignores_invalid_ids_and_giant_skill_files() {
    let tmp = TempDirGuard::new("scan-ids");
    let workspace = tmp.0.join("workspace");
    let data = tmp.0.join("data");
    let global = tmp.0.join("global");
    ensure_private_dir(&data).unwrap();
    fs::create_dir_all(&global).unwrap();
    let skills = workspace.join(".agents/skills");
    let bad = skills.join("Bad_ID");
    fs::create_dir_all(&bad).unwrap();
    fs::write(bad.join("SKILL.md"), VALID_SKILL_MD).unwrap();
    let giant = skills.join("giant-skill");
    fs::create_dir_all(&giant).unwrap();
    let huge = format!("{VALID_SKILL_MD}\n{}", "x".repeat(70 * 1024));
    fs::write(giant.join("SKILL.md"), huge).unwrap();
    let store = SkillStore::new_with_global_dir(&data, &workspace, &global).unwrap();
    assert!(store.list().unwrap().is_empty());
    assert!(
        brisa_learn::load_active_skills(&workspace, &data, "repo", Some(&global))
            .unwrap()
            .is_empty()
    );
    let mut store = store;
    store.approve_trust().unwrap();
    assert!(store.pending_trust_changes().unwrap().is_empty());
}

#[test]
fn public_verify_tree_and_skill_hash_helpers() {
    let tmp = TempDirGuard::new("helpers");
    let workspace = tmp.0.join("workspace");
    let skill_dir = write_verify_fixture(&workspace, "verify-web");
    assert_eq!(
        brisa_learn::sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    let md_hash = brisa_learn::verify_skill_md_sha256(&skill_dir).unwrap();
    assert_eq!(
        md_hash,
        brisa_learn::sha256_hex(&fs::read(skill_dir.join("SKILL.md")).unwrap())
    );
    let hashes = brisa_learn::verify_tree_file_hashes(&skill_dir).unwrap();
    assert_eq!(hashes.get("SKILL.md"), Some(&md_hash));
    assert_eq!(
        hashes.get("references/features/login.md"),
        Some(&brisa_learn::sha256_hex(
            &fs::read(skill_dir.join("references/features/login.md")).unwrap()
        ))
    );
    assert!(hashes.contains_key("references/features/README.md"));
    assert!(hashes.contains_key("references/multi-surface-journeys.md"));
    assert_eq!(
        brisa_learn::compute_verify_tree_hash(&skill_dir)
            .unwrap()
            .len(),
        64
    );
}

#[test]
fn run_pinned_doctor_requires_current_pin_and_uses_snapshot_doctor() {
    let tmp = TempDirGuard::new("pinned-doctor");
    let workspace = tmp.0.join("workspace");
    let data = tmp.0.join("data");
    let global = tmp.0.join("global");
    ensure_private_dir(&data).unwrap();
    fs::create_dir_all(&global).unwrap();
    let skill_dir = write_verify_fixture(&workspace, "verify-web");
    let mut store = SkillStore::new_with_global_dir(&data, &workspace, &global).unwrap();

    assert!(matches!(
        store.run_pinned_doctor(&skill_dir, &workspace, Duration::from_secs(5)),
        Err(LearnError::Validation(ref msg)) if msg == "skill sin pin o pin desactualizado"
    ));

    pin_verify_skill(&mut store, &skill_dir).unwrap();
    let out = store
        .run_pinned_doctor(&skill_dir, &workspace, Duration::from_secs(5))
        .unwrap();
    assert!(out.success);
    assert_eq!(out.stdout.trim(), "ok");

    let feature = skill_dir.join("references/features/login.md");
    fs::write(
        &feature,
        format!("{}\n- cambio\n", fs::read_to_string(&feature).unwrap()),
    )
    .unwrap();
    assert!(matches!(
        store.run_pinned_doctor(&skill_dir, &workspace, Duration::from_secs(5)),
        Err(LearnError::Validation(ref msg)) if msg == "skill sin pin o pin desactualizado"
    ));
    pin_verify_skill(&mut store, &skill_dir).unwrap();
    let out = store
        .run_pinned_doctor(&skill_dir, &workspace, Duration::from_secs(5))
        .unwrap();
    assert!(out.success);

    let changed_skill =
        VALID_SKILL_MD.replace("doctor: \"printf ok\"", "doctor: \"printf pinned\"");
    fs::write(skill_dir.join("SKILL.md"), changed_skill).unwrap();
    assert!(store
        .run_pinned_doctor(&skill_dir, &workspace, Duration::from_secs(5))
        .is_err());
    pin_verify_skill(&mut store, &skill_dir).unwrap();
    let out = store
        .run_pinned_doctor(&skill_dir, &workspace, Duration::from_secs(5))
        .unwrap();
    assert_eq!(out.stdout.trim(), "pinned");
}
