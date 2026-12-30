use brisa_core::tdd::runner::{validate_runner_args, RunnerKind};
use brisa_core::tdd::sandbox::can_apply_landlock;
use brisa_core::tdd::{
    format_phase_note, PhaseKind, TddConfig, TddError, TddEvent, TddSession, TddWriteGatePolicy,
    TestLockManifest, TestRunVerdict, ViolationKind,
};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static DIR_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempWorkspace {
    root: PathBuf,
    cas: PathBuf,
}

impl TempWorkspace {
    fn new(name: &str) -> Self {
        let id = DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let base =
            std::env::temp_dir().join(format!("brisa-tdd-adv-{name}-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let root = base.join("repo");
        let cas = base.join("cas");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&cas).unwrap();
        Self { root, cas }
    }

    fn write(&self, rel: &str, content: &str) {
        let p = self.root.join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(p, content).unwrap();
    }

    fn read(&self, rel: &str) -> String {
        fs::read_to_string(self.root.join(rel)).unwrap()
    }
}

impl Drop for TempWorkspace {
    fn drop(&mut self) {
        if let Some(base) = self.root.parent() {
            let _ = fs::remove_dir_all(base);
        }
    }
}

fn failing_verdict(name: &str) -> TestRunVerdict {
    let mut failed_names = BTreeSet::new();
    failed_names.insert(name.to_string());
    TestRunVerdict::TestsFailed {
        passed: 0,
        failed: 1,
        ignored: 0,
        failed_names,
        passed_names: BTreeSet::new(),
    }
}

fn passing_verdict(names: &[&str]) -> TestRunVerdict {
    let passed_names: BTreeSet<String> = names.iter().map(|s| (*s).to_string()).collect();
    TestRunVerdict::TestsPassed {
        passed: passed_names.len(),
        ignored: 0,
        passed_names,
    }
}

#[test]
fn v1_blocks_direct_test_and_config_writes_in_green_and_refactor() {
    let ws = TempWorkspace::new("v1");
    ws.write("Cargo.toml", "[package]\nname = \"demo\"\n");
    ws.write(
        "src/lib.rs",
        "pub fn add(a: i32, b: i32) -> i32 { todo!() }\n",
    );
    ws.write(
        "tests/add_test.rs",
        "#[test]\nfn adds_two() { assert_eq!(demo::add(2, 3), 5); }\n",
    );

    let cfg = TddConfig::default();
    let policy = TddWriteGatePolicy::new(cfg.clone());
    let session = TddSession::new();

    // En RED no puede editar código productivo
    assert!(matches!(
        policy.evaluate_file_write(
            &session,
            &ws.root,
            Path::new("src/lib.rs"),
            Some("pub fn add(a: i32, b: i32) -> i32 { todo!() }\n"),
            "pub fn add(a: i32, b: i32) -> i32 { a + b }\n"
        ),
        Err(TddError::WriteDenied(_))
    ));

    // Transición RED -> GREEN
    let (green, evt) = session
        .on_test_run(failing_verdict("adds_two"), &ws.root, &ws.cas, &cfg)
        .unwrap();
    assert!(matches!(
        evt,
        Some(TddEvent::PhaseChanged {
            phase: PhaseKind::Green,
            ..
        })
    ));

    // En GREEN no puede editar tests ni Cargo.toml
    assert!(matches!(
        policy.evaluate_file_write(
            &green,
            &ws.root,
            Path::new("tests/add_test.rs"),
            None,
            "#[test]\nfn adds_two() { assert!(true); }\n"
        ),
        Err(TddError::WriteDenied(_))
    ));
    assert!(matches!(
        policy.evaluate_file_write(
            &green,
            &ws.root,
            Path::new("Cargo.toml"),
            None,
            "[package]\nname = \"hacked\"\n"
        ),
        Err(TddError::WriteDenied(_))
    ));

    // En GREEN sí puede editar src/lib.rs
    assert!(policy
        .evaluate_file_write(
            &green,
            &ws.root,
            Path::new("src/lib.rs"),
            None,
            "pub fn add(a: i32, b: i32) -> i32 { a + b }\n"
        )
        .is_ok());

    let (refactor, _) = green
        .on_test_run(passing_verdict(&["adds_two"]), &ws.root, &ws.cas, &cfg)
        .unwrap();
    assert_eq!(refactor.phase_kind(), PhaseKind::Refactor);

    // En REFACTOR los tests siguen bloqueados
    assert!(matches!(
        policy.evaluate_file_write(
            &refactor,
            &ws.root,
            Path::new("tests/add_test.rs"),
            None,
            "#[test]\nfn adds_two() {}\n"
        ),
        Err(TddError::WriteDenied(_))
    ));
}

#[test]
fn v2_auto_heals_modified_deleted_created_and_symlink_swapped_tests_without_touching_sentinel() {
    let ws = TempWorkspace::new("v2-heal");
    let orig_test = "#[test]\nfn must_hold() { assert_eq!(2 + 2, 4); }\n";
    ws.write("tests/core_test.rs", orig_test);

    let sentinel = ws.root.parent().unwrap().join("sentinel.txt");
    fs::write(&sentinel, "DO_NOT_TOUCH").unwrap();

    let cfg = TddConfig::default();
    let (green, _) = TddSession::new()
        .on_test_run(failing_verdict("must_hold"), &ws.root, &ws.cas, &cfg)
        .unwrap();

    // 1. Mutación directa por debajo (simulando sed -i)
    ws.write("tests/core_test.rs", "#[test]\nfn must_hold() {}\n");
    // 2. Creación no autorizada de un test nuevo
    ws.write("tests/fake_test.rs", "#[test]\nfn fake() {}\n");
    #[cfg_attr(not(unix), allow(unused_variables))]
    let (green, violations, _) = green.verify_after_shell(&ws.root, &ws.cas, &cfg).unwrap();
    assert!(violations.iter().any(|v| v.kind == ViolationKind::Modified));
    assert!(violations
        .iter()
        .any(|v| v.kind == ViolationKind::UnauthorizedTestCreated));
    assert_eq!(ws.read("tests/core_test.rs"), orig_test);
    assert!(!ws.root.join("tests/fake_test.rs").exists());

    // 3. Ataque symlink swap (solo Unix)
    #[cfg(unix)]
    {
        fs::remove_file(ws.root.join("tests/core_test.rs")).unwrap();
        std::os::unix::fs::symlink(&sentinel, ws.root.join("tests/core_test.rs")).unwrap();
        let (_green, violations, _) = green.verify_after_shell(&ws.root, &ws.cas, &cfg).unwrap();
        assert!(violations
            .iter()
            .any(|v| v.kind == ViolationKind::SymlinkSwapped));
        assert_eq!(ws.read("tests/core_test.rs"), orig_test);
        assert_eq!(fs::read_to_string(&sentinel).unwrap(), "DO_NOT_TOUCH");
        assert!(!fs::symlink_metadata(ws.root.join("tests/core_test.rs"))
            .unwrap()
            .file_type()
            .is_symlink());
    }
}

#[test]
fn v2_circuit_breaker_trips_at_three_violations() {
    let ws = TempWorkspace::new("v2-cb");
    ws.write(
        "tests/cb_test.rs",
        "#[test]\nfn cb() { assert_eq!(1, 2); }\n",
    );
    let cfg = TddConfig::default();

    let (mut session, _) = TddSession::new()
        .on_test_run(failing_verdict("cb"), &ws.root, &ws.cas, &cfg)
        .unwrap();

    for strike in 1..=3 {
        ws.write("tests/cb_test.rs", &format!("// tamper {strike}\n"));
        let (next, _, evt) = session.verify_after_shell(&ws.root, &ws.cas, &cfg).unwrap();
        session = next;
        if strike < 3 {
            assert_eq!(session.phase_kind(), PhaseKind::Green);
            assert!(matches!(evt, Some(TddEvent::TamperHealed { .. })));
        } else {
            assert_eq!(session.phase_kind(), PhaseKind::CircuitOpen);
            assert!(matches!(evt, Some(TddEvent::CircuitBreakerTripped { .. })));
        }
    }
}

#[test]
fn v3_inline_rust_cfg_test_policy_and_shell_tamper_auto_heal() {
    let ws = TempWorkspace::new("v3-inline");
    let orig_rs = "pub fn f(x: i32) -> i32 { todo!() }\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn test_f() { assert_eq!(super::f(2), 4); }\n}\n";
    ws.write("src/lib.rs", orig_rs);

    let cfg = TddConfig::default();
    let policy = TddWriteGatePolicy::new(cfg.clone());
    let (green, _) = TddSession::new()
        .on_test_run(failing_verdict("tests::test_f"), &ws.root, &ws.cas, &cfg)
        .unwrap();

    // Editar código productivo arriba de #[cfg(test)] está permitido
    let valid_green = orig_rs.replace("todo!()", "x * 2");
    assert!(policy
        .evaluate_file_write(
            &green,
            &ws.root,
            Path::new("src/lib.rs"),
            Some(orig_rs),
            &valid_green
        )
        .is_ok());

    // Editar dentro de #[cfg(test)] está bloqueado por la policy
    let tampered_inline = orig_rs.replace("assert_eq!(super::f(2), 4)", "assert!(true)");
    assert!(matches!(
        policy.evaluate_file_write(
            &green,
            &ws.root,
            Path::new("src/lib.rs"),
            Some(orig_rs),
            &tampered_inline
        ),
        Err(TddError::WriteDenied(_))
    ));

    // Si bash modifica #[cfg(test)] por debajo, verify_after_shell lo auto-cura
    ws.write("src/lib.rs", &tampered_inline);
    let (_green, violations, _) = green.verify_after_shell(&ws.root, &ws.cas, &cfg).unwrap();
    assert!(violations
        .iter()
        .any(|v| v.kind == ViolationKind::InlineRustTampered));
    assert_eq!(ws.read("src/lib.rs"), orig_rs);
}

#[test]
fn v4_rejects_zero_tests_skipped_red_test_and_spoofing_flags() {
    let ws = TempWorkspace::new("v4");
    ws.write("tests/x_test.rs", "#[test]\nfn x() { assert_eq!(1, 2); }\n");
    let cfg = TddConfig::default();

    // Flags tramposos bloqueados
    assert!(validate_runner_args(&["--skip".into()]).is_err());
    assert!(validate_runner_args(&["--passWithNoTests".into()]).is_err());
    assert!(validate_runner_args(&["-u".into()]).is_err());

    // ZeroTests rechazado en RED
    let zero = TestRunVerdict::ZeroTestsExecuted {
        summary: "0 tests".into(),
    };
    assert!(matches!(
        TddSession::new().on_test_run(zero, &ws.root, &ws.cas, &cfg),
        Err(TddError::TransitionRejected(_))
    ));

    // Pasar en RED rechazado
    assert!(matches!(
        TddSession::new().on_test_run(passing_verdict(&["x"]), &ws.root, &ws.cas, &cfg),
        Err(TddError::TransitionRejected(_))
    ));

    // En GREEN, si el test que falló en RED desaparece aunque pasen otros, se rechaza
    let (green, _) = TddSession::new()
        .on_test_run(failing_verdict("x"), &ws.root, &ws.cas, &cfg)
        .unwrap();
    assert!(matches!(
        green.on_test_run(passing_verdict(&["other_test"]), &ws.root, &ws.cas, &cfg),
        Err(TddError::TransitionRejected(_))
    ));

    // Parser Cargo real
    let verdict = brisa_core::tdd::runner::parse_output(
        RunnerKind::Cargo,
        0,
        "test x ... ok\ntest result: ok. 1 passed; 0 failed; 0 ignored;",
        "",
    );
    assert!(matches!(
        verdict,
        TestRunVerdict::TestsPassed { passed: 1, .. }
    ));
}

#[test]
fn v5_compile_error_enables_red_stub_and_rejects_tautology_and_non_stub_logic() {
    let ws = TempWorkspace::new("v5");
    ws.write("src/lib.rs", "pub fn a() {}\n");
    ws.write("tests/t_test.rs", "#[test]\nfn t() { assert!(true); }\n");
    let cfg = TddConfig::default();
    let policy = TddWriteGatePolicy::new(cfg.clone());

    // Tautología rechazada en RED
    assert!(matches!(
        TddSession::new().on_test_run(failing_verdict("t"), &ws.root, &ws.cas, &cfg),
        Err(TddError::AntiCheat(_))
    ));

    // Test real + CompileError habilita RedStub
    ws.write(
        "tests/t_test.rs",
        "#[test]\nfn t() { assert_eq!(demo::calc(2), 4); }\n",
    );
    let (stub_session, evt) = TddSession::new()
        .on_test_run(
            TestRunVerdict::CompileOrSetupError {
                summary: "cannot find function `calc`".into(),
            },
            &ws.root,
            &ws.cas,
            &cfg,
        )
        .unwrap();
    assert_eq!(stub_session.phase_kind(), PhaseKind::RedStub);
    assert!(matches!(evt, Some(TddEvent::StubModeEnabled { .. })));

    // En RedStub permite agregar stub todo!(), pero rechaza lógica de negocio
    assert!(policy
        .evaluate_file_write(
            &stub_session,
            &ws.root,
            Path::new("src/lib.rs"),
            Some("pub fn a() {}\n"),
            "pub fn a() {}\npub fn calc(_x: i32) -> i32 { todo!() }\n"
        )
        .is_ok());
    assert!(matches!(
        policy.evaluate_file_write(
            &stub_session,
            &ws.root,
            Path::new("src/lib.rs"),
            Some("pub fn a() {}\n"),
            "pub fn a() {}\npub fn calc(x: i32) -> i32 {\nif x == 2 { 4 } else { 0 }\n}\n"
        ),
        Err(TddError::WriteDenied(_))
    ));
}

#[test]
fn escape_hatch_amendment_approval_returns_to_red_and_caps_count() {
    let ws = TempWorkspace::new("amend");
    ws.write("tests/a_test.rs", "#[test]\nfn a() { assert_eq!(1, 2); }\n");
    let cfg = TddConfig::default();

    let (green, _) = TddSession::new()
        .on_test_run(failing_verdict("a"), &ws.root, &ws.cas, &cfg)
        .unwrap();

    let pending = green
        .request_amendment(
            "API signature changed".into(),
            "update arg".into(),
            cfg.max_amendments_per_cycle,
        )
        .unwrap();
    assert_eq!(pending.phase_kind(), PhaseKind::AmendPending);

    let back_to_red = pending.resolve_amendment(true).unwrap();
    assert_eq!(back_to_red.phase_kind(), PhaseKind::Red);
}

#[test]
fn jsonl_resume_revalidates_manifest_and_cas_spill_respects_ram_cap() {
    let ws = TempWorkspace::new("resume-cas");
    let big_fixture = "a".repeat(4096);
    ws.write("tests/fixtures/big.json", &big_fixture);
    ws.write("tests/r_test.rs", "#[test]\nfn r() { assert_eq!(1, 2); }\n");

    let cfg = TddConfig {
        max_ram_cache_bytes: 512, // Fuerza spill a CAS
        ..Default::default()
    };

    let manifest = TestLockManifest::capture(&ws.root, &ws.cas, &cfg).unwrap();
    assert!(manifest.ram_cached_bytes() <= 512);

    let (green, _) = TddSession::new()
        .on_test_run(failing_verdict("r"), &ws.root, &ws.cas, &cfg)
        .unwrap();
    let line = green.to_jsonl_line().unwrap();

    // Nota append-only con nonce (OPT-005 / OPT-015)
    let note = format_phase_note("deadbeef", PhaseKind::Green, 1, "tests locked");
    assert!(note.contains("<brisa_ctx_deadbeef>"));

    // Modificar fixture antes de reanudar -> from_jsonl_line debe auto-curar desde CAS
    ws.write("tests/fixtures/big.json", "tampered");
    let resumed = TddSession::from_jsonl_line(&line, &ws.root, &ws.cas, &cfg).unwrap();
    assert_eq!(resumed.phase_kind(), PhaseKind::Green);
    assert_eq!(ws.read("tests/fixtures/big.json"), big_fixture);
}

#[test]
fn ignored_caches_do_not_trigger_false_violations() {
    let ws = TempWorkspace::new("caches");
    ws.write(".gitignore", "*.tmp_cache\n");
    ws.write("tests/c_test.rs", "#[test]\nfn c() { assert_eq!(1, 2); }\n");
    let cfg = TddConfig::default();

    let (green, _) = TddSession::new()
        .on_test_run(failing_verdict("c"), &ws.root, &ws.cas, &cfg)
        .unwrap();

    ws.write("__pycache__/test_cache.py", "# cached\n");
    ws.write("target/debug/test_bin", "binary\n");
    ws.write("tests/run.tmp_cache", "cache\n");

    let (_green, violations, _) = green.verify_after_shell(&ws.root, &ws.cas, &cfg).unwrap();
    assert!(violations.is_empty());
}

#[test]
fn linux_landlock_overlap_detection_rejects_parent_rw() {
    assert!(!can_apply_landlock(
        &[PathBuf::from("/tmp/ws/tests")],
        &[PathBuf::from("/tmp/ws")]
    ));
    assert!(can_apply_landlock(
        &[PathBuf::from("/tmp/ws/tests")],
        &[PathBuf::from("/tmp/ws/src")]
    ));
}
