//! Pruebas de TDD Asimétrico Two-Room (Holdout privado) y Mutation-Lite diff-scoped (`KB-045`, `CA-017`, `ADR-011`).

use brisa_core::factory::{EvidenceArtifact, FactoryOrder, PlaybookKind, ProtectedZonesPolicy};
use brisa_core::security::WriteGatePolicy;
use brisa_core::tdd::{
    apply_two_room_and_mutation, generate_diff_scoped_mutants, run_holdout_verification,
    run_mutation_lite, DiffHunk, HoldoutIsolationGate, HoldoutStore, HoldoutTestFile,
    TestRunVerdict,
};
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let p = std::env::temp_dir().join(format!("brisa-kb045-{tag}-{}-{ts}", std::process::id()));
    fs::create_dir_all(&p).expect("create temp");
    p
}

#[test]
fn two_room_holdout_blocks_implementer_access_and_runs_in_ephemeral_copy() {
    let base = temp_dir("holdout");
    let ws = base.join("ws");
    let data = base.join("data");
    fs::create_dir_all(ws.join("src")).expect("ws src");
    fs::write(
        ws.join("src/lib.rs"),
        "pub fn add(a: i32, b: i32) -> i32 { a + b }\n",
    )
    .expect("write lib");

    // 1. HoldoutStore vive estrictamente fuera del repo en <brisa_data_dir>.
    let store = HoldoutStore::for_order(&data, &ws, "ORD-1").expect("holdout store");
    assert!(store.holdout_dir.starts_with(&data));
    assert!(!ws.join(".brisa").exists());

    store
        .save_tests(&[HoldoutTestFile {
            rel_target_path: "tests/holdout_add.rs".into(),
            content: "#[test] fn secret_edge() { assert_eq!(2 + 2, 4); }\n".into(),
        }])
        .expect("save holdout");

    // 2. Implementer nunca puede acceder a rutas Holdout ni al directorio de datos TDD.
    let iso_gate = HoldoutIsolationGate::new(data.clone());
    assert!(iso_gate
        .evaluate_write(&ws, &store.holdout_dir.join("manifest.json"), None, "x")
        .is_err());
    assert!(iso_gate
        .evaluate_shell(&format!(
            "cat {}/manifest.json",
            store.holdout_dir.display()
        ))
        .is_err());
    assert!(iso_gate
        .evaluate_write(&ws, Path::new("holdout/secret.rs"), None, "x")
        .is_err());
    assert!(iso_gate
        .evaluate_shell("cat $XDG_DATA_HOME/brisa/projects/x/tdd/ORD-1/manifest.json")
        .is_err());
    assert!(iso_gate
        .evaluate_shell("cat 'h'o'ldout'/secret.rs")
        .is_err());
    assert!(iso_gate
        .evaluate_write(&ws, Path::new("src/lib.rs"), None, "ok")
        .is_ok());

    // 3. Verifier ejecuta Holdout en copia efímera sin contaminar el workspace real.
    let verdict = run_holdout_verification(&data, &ws, "ORD-1", "head-1", |ephemeral_root| {
        assert!(ephemeral_root.join("tests/holdout_add.rs").exists());
        let mut passed = BTreeSet::new();
        passed.insert("secret_edge".into());
        Ok(TestRunVerdict::TestsPassed {
            passed: 1,
            ignored: 0,
            passed_names: passed,
        })
    })
    .expect("run holdout");
    assert!(verdict.passed);
    assert_eq!(verdict.executed_count, 1);
    assert!(!ws.join("tests/holdout_add.rs").exists());

    // 4. ZeroTestsExecuted y CompileOrSetupError fallan sin filtrar código/rutas holdout.
    let zero_verdict = run_holdout_verification(&data, &ws, "ORD-1", "head-1", |_| {
        Ok(TestRunVerdict::ZeroTestsExecuted {
            summary: "SECRET_TEST_NAME_LEAK".into(),
        })
    })
    .expect("run zero");
    assert!(!zero_verdict.passed);
    assert!(!zero_verdict.summary.contains("SECRET_TEST_NAME_LEAK"));

    let compile_verdict = run_holdout_verification(&data, &ws, "ORD-1", "head-1", |_| {
        Ok(TestRunVerdict::CompileOrSetupError {
            summary: "tests/holdout_add.rs: secret_edge".into(),
        })
    })
    .expect("run compile err");
    assert!(!compile_verdict.passed);
    assert!(!compile_verdict.summary.contains("secret_edge"));

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn mutation_lite_diff_scoped_blocks_factory_merge_when_mutant_survives() {
    let base = temp_dir("mutation");
    let ws = base.join("ws");
    let data = base.join("data");
    fs::create_dir_all(ws.join("src")).expect("ws src");
    fs::write(
        ws.join("src/calc.rs"),
        "pub fn is_adult(age: u8) -> bool {\n    age >= 18\n}\n\npub fn ok() -> bool {\n    true\n}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn t() { assert!(super::is_adult(18)); }\n}\n",
    )
    .expect("write calc");

    let mutants = generate_diff_scoped_mutants(
        &ws,
        &[DiffHunk {
            rel_path: "src/calc.rs".into(),
            modified_lines: vec![2, 6, 12], // línea 12 está dentro de #[cfg(test)] y debe ignorarse
        }],
        5,
    )
    .expect("generate mutants");
    assert_eq!(mutants.len(), 2);
    assert!(mutants.iter().all(|m| m.line_number != 12));

    // Simular 1 mutante matado y 1 sobreviviente.
    let mut call = 0usize;
    let rep = run_mutation_lite(
        &data,
        &ws,
        "ORD-MUT",
        &mutants,
        Duration::from_secs(5),
        |_wt_root, _timeout| {
            call += 1;
            if call == 1 {
                let mut failed = BTreeSet::new();
                failed.insert("t".into());
                Ok(TestRunVerdict::TestsFailed {
                    passed: 0,
                    failed: 1,
                    ignored: 0,
                    failed_names: failed,
                    passed_names: BTreeSet::new(),
                })
            } else {
                let mut passed = BTreeSet::new();
                passed.insert("t".into());
                Ok(TestRunVerdict::TestsPassed {
                    passed: 1,
                    ignored: 0,
                    passed_names: passed,
                })
            }
        },
    )
    .expect("run mutation");
    assert_eq!(rep.killed, 1);
    assert_eq!(rep.survived, 1);
    assert!(!rep.is_gate_green());

    // Acople con FactoryOrder: un mutante sobreviviente bloquea advance_to_decision().
    let holdout_ok = brisa_core::tdd::HoldoutVerdict {
        order_id: "ORD-MUT".into(),
        head_sha: "head-m".into(),
        passed: true,
        executed_count: 1,
        failed_count: 0,
        summary: "ok".into(),
    };
    let mut ev = EvidenceArtifact {
        order_id: "ORD-MUT".into(),
        head_sha: "head-m".into(),
        files_changed: 1,
        lines_added: 4,
        lines_removed: 0,
        risk_zone: "low".into(),
        e2e_passed: true,
        invariants_passed: true,
        holdout_passed: None,
        mutation_survived: None,
        cross_model_verdict: "approved".into(),
        trace_paths: Vec::new(),
        created_at_unix: 1_700_000_000,
    };
    apply_two_room_and_mutation(&mut ev, &holdout_ok, &rep);

    let mut order = FactoryOrder::new(
        "ORD-MUT",
        "Calc",
        "feat/calc",
        PlaybookKind::Feature,
        "head-m",
        vec!["src/calc.rs".into()],
    );
    order.start_dev("head-m").expect("dev");
    order
        .submit_for_verification("head-m", vec!["src/calc.rs".into()])
        .expect("verify");
    order.attach_evidence(ev).expect("attach");
    assert!(order
        .advance_to_decision(&ProtectedZonesPolicy::default())
        .is_err());

    let _ = fs::remove_dir_all(&base);
}
