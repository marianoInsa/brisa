use brisa_core::design::artifacts::{HypothesisExperiment, PENDING_DESIGN_MARKER};
use brisa_core::design::{
    export_design_to_repo, suggest_hdd_escalation, AdversarialCritiqueReport, CandidateApproach,
    CognitivePipeline, CritiqueVerdict, DecisionMatrixArtifact, DescribeArtifact,
    DesignPlanArtifact, DiagnoseArtifact, HddError, HddPaths, HddPhase, HddProfile, HddWorkflow,
    JudgmentTag, MatrixCell, ProblemStatementArtifact, ReflectiveHeader, SharedHddWriteGate,
    UseCaseItem, UseCasesArtifact, WorkType, MAX_COGNITIVE_FLOWS,
};
use brisa_core::security::{
    ActionDecision, ApprovalMode, DefaultProtectedZones, Redactor, SecurityEngine, ToolAction,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let p = std::env::temp_dir().join(format!(
            "brisa-hdd-{prefix}-{}-{}",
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

fn header(where_at: &str) -> ReflectiveHeader {
    ReflectiveHeader {
        what_we_know: vec!["hecho 1".into()],
        what_we_need_to_know: vec!["duda 1?".into()],
        where_we_are_at: where_at.into(),
        where_we_are_going: "siguiente etapa".into(),
    }
}

fn valid_matrix(all_green: bool, with_status_quo: bool) -> DecisionMatrixArtifact {
    let mut approaches = vec![
        CandidateApproach {
            id: "opt_a".into(),
            title: "Enfoque A".into(),
            summary: "Directo".into(),
        },
        CandidateApproach {
            id: "opt_b".into(),
            title: "Enfoque B".into(),
            summary: "Modular".into(),
        },
    ];
    if with_status_quo {
        approaches.push(CandidateApproach {
            id: "status_quo".into(),
            title: "Mantener actual".into(),
            summary: "Sin cambios".into(),
        });
    }
    let tag_b = if all_green {
        JudgmentTag::Desirable
    } else {
        JudgmentTag::Challenge
    };
    let mut cells = vec![
        MatrixCell {
            criterion: "Simplicidad".into(),
            approach_id: "opt_a".into(),
            objective_aspect_text: "Bajo acoplamiento?".into(),
            judgment_tag: JudgmentTag::Challenge,
            inline_questions: vec!["impacto en memoria?".into()],
        },
        MatrixCell {
            criterion: "Simplicidad".into(),
            approach_id: "opt_b".into(),
            objective_aspect_text: "Requiere mas archivos".into(),
            judgment_tag: tag_b,
            inline_questions: vec![],
        },
    ];
    if with_status_quo {
        cells.push(MatrixCell {
            criterion: "Simplicidad".into(),
            approach_id: "status_quo".into(),
            objective_aspect_text: "No resuelve el fallo".into(),
            judgment_tag: JudgmentTag::Blocking,
            inline_questions: vec![],
        });
    }
    DecisionMatrixArtifact {
        decision_question: "Como aislar el modulo?".into(),
        salient_criteria: vec!["Simplicidad".into()],
        candidate_approaches: approaches,
        matrix_cells: cells,
        document_of_despair: "Evitar mutar estado global sin locks".into(),
    }
}

#[test]
fn hdd_10_state_machine_gates_artifacts_and_zero_repo_pollution() {
    let ws = TempDirGuard::new("ws");
    let data = TempDirGuard::new("data");
    let paths = HddPaths::resolve(&data.0, &ws.0, "prob-1").expect("paths");

    // Cero .brisa/ o .hammock/ en el repo.
    assert!(!ws.0.join(".brisa").exists());
    assert!(!ws.0.join(".hammock").exists());

    let mut wf = HddWorkflow::new("prob-1", HddProfile::Deep);
    let gate = SharedHddWriteGate::new(wf.profile, wf.phase);
    let mut sec = SecurityEngine::new(ApprovalMode::Auto, ws.0.clone(), Some(data.0.clone()));
    sec.add_write_gate(Arc::new(gate.clone()));

    // Compuerta 1: bloqueo físico pre-DEV en perfil Deep.
    assert!(matches!(
        sec.evaluate(&ToolAction::WriteFile {
            path: Path::new("src/main.rs"),
            new_content: "fn main() {}",
        }),
        ActionDecision::Deny { .. }
    ));
    assert!(matches!(
        sec.evaluate(&ToolAction::ShellCommand {
            command: "git commit --no-verify -m x",
        }),
        ActionDecision::Deny { .. }
    ));
    assert!(matches!(
        sec.evaluate(&ToolAction::ShellCommand {
            command: "cp scratch/prob-1/exp.rs src/lib.rs",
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
            command: "python3 -c 'open(\"a\",\"w\")'",
        }),
        ActionDecision::Deny { .. }
    ));
    assert!(matches!(
        sec.evaluate(&ToolAction::ShellCommand {
            command: "cat scratch/prob-1/exp.rs > src/lib.rs",
        }),
        ActionDecision::Deny { .. }
    ));

    // Rechaza solución incrustada en 01-describe.
    let bad_desc = DescribeArtifact {
        header: header("DESCRIBE"),
        paragraph: "Usuario dice falla login, implementar con redis.".into(),
    };
    assert!(matches!(
        wf.advance_to_diagnose(&bad_desc),
        Err(HddError::ArtifactInvalid(_))
    ));

    let good_desc = DescribeArtifact {
        header: header("DESCRIBE"),
        paragraph: "Usuario dice que la sesion expira a los 5 segundos.".into(),
    };
    wf.advance_to_diagnose(&good_desc).unwrap();

    // Rechaza framing "no tenemos la funcionalidad".
    let bad_diag = DiagnoseArtifact {
        header: header("DIAGNOSE"),
        work_type: WorkType::Bug,
        known_facts: vec!["no tenemos la funcionalidad de refresh".into()],
        context_and_scale: "100 req/s".into(),
        explicit_constraints: vec!["< 5 MB".into()],
        unstated_requirements: vec![],
        known_unknowns: vec!["donde vence el token?".into()],
        hypotheses_and_experiments: vec![],
        codebase_evidence_refs: vec!["src/auth.rs".into()],
        prior_art_critique: "ninguno".into(),
    };
    assert!(wf.advance_to_delimit(&bad_diag).is_err());

    let good_diag = DiagnoseArtifact {
        header: header("DIAGNOSE"),
        work_type: WorkType::Bug,
        known_facts: vec!["el TTL se guarda en segundos pero se lee en ms".into()],
        context_and_scale: "100 req/s".into(),
        explicit_constraints: vec!["< 5 MB".into()],
        unstated_requirements: vec!["mantener sesiones previas".into()],
        known_unknowns: vec!["afecta a refresh tokens?".into()],
        hypotheses_and_experiments: vec![HypothesisExperiment {
            hypothesis: "multiplicacion x1000 faltante".into(),
            prewritten_result_template: "ttl_ms == 5000".into(),
            scratch_experiment_path: "scratch/prob-1/repro.rs".into(),
            executed: true,
        }],
        codebase_evidence_refs: vec!["src/auth.rs:42".into()],
        prior_art_critique: "modulo actual mezcla unidades".into(),
    };
    wf.advance_to_delimit(&good_diag).unwrap();

    let mut prob = ProblemStatementArtifact {
        header: header("DELIMIT"),
        symptom_to_problem_title: "Desajuste de unidades TTL en sesion".into(),
        problem_statement_succinct: "Normalizar TTL a ms en la capa de sesion".into(),
        explicitly_out_of_scope: vec!["Redis externo".into()],
        approved_by_human: true,
        approved_at: Some(12345),
        spec_hash: String::new(),
    };
    let mut use_cases = UseCasesArtifact {
        header: header("DELIMIT"),
        items: vec![UseCaseItem {
            id: "UC-1".into(),
            what_user_accomplishes: "Renovar sesion sin expirar".into(),
            how_mechanism: PENDING_DESIGN_MARKER.into(),
        }],
    };
    let spec_hash = wf
        .approve_and_advance_to_direction(&mut prob, &use_cases)
        .unwrap();
    assert_eq!(spec_hash.len(), 64);

    // Matriz totalmente verde rechazada; sin status_quo rechazada.
    let critique = AdversarialCritiqueReport {
        spec_hash: spec_hash.clone(),
        complecting_findings: vec![],
        all_green_column_detected: false,
        missing_unknowns_detected: false,
        spec_drift_detected: false,
        overengineering_findings: vec![],
        verdict: CritiqueVerdict::Pass,
        clean_window_verified: true,
    };
    assert!(matches!(
        wf.enter_incubate(
            &paths,
            &valid_matrix(true, true),
            true,
            &critique,
            60_000,
            0
        ),
        Err(HddError::MatrixInvalid(_))
    ));
    assert!(matches!(
        wf.enter_incubate(
            &paths,
            &valid_matrix(false, false),
            true,
            &critique,
            60_000,
            0
        ),
        Err(HddError::MatrixInvalid(_))
    ));

    // Entra en INCUBATE durable.
    wf.enter_incubate(
        &paths,
        &valid_matrix(false, true),
        true,
        &critique,
        60_000,
        0,
    )
    .unwrap();
    assert_eq!(wf.phase, HddPhase::Incubate);
    let loaded = HddWorkflow::load_jsonl(&paths).unwrap();
    assert_eq!(loaded.phase, HddPhase::Incubate);

    // /inbox agrega idea; reanudar exige revisión consciente.
    let redactor = Redactor::from_key([5u8; 32]);
    wf.append_inbox(&paths, "revisar clock skew", &redactor)
        .unwrap();
    assert!(wf.resume_from_incubate(1, false).is_err());
    wf.resume_from_incubate(1, true).unwrap();
    assert_eq!(wf.phase, HddPhase::Design);

    // DESIGN -> DEV exige How completo y spec_hash vigente.
    use_cases.items[0].how_mechanism = "Convertir explicitamente ttl_secs * 1000".into();
    let plan = DesignPlanArtifact {
        header: header("DESIGN"),
        selected_approach_id: "opt_a".into(),
        problem_statement_hash: spec_hash,
        module_boundaries: vec!["session".into()],
        public_contracts_and_invariants: vec!["ttl_ms > 0".into()],
        files_to_modify: vec!["src/auth.rs".into()],
        use_case_how_mappings: vec![("UC-1".into(), "ttl_secs * 1000".into())],
        external_verification_commands: vec!["cargo test".into()],
        backtrack_triggers: vec!["ttl negativo en config".into()],
    };
    wf.advance_to_dev(&plan, &use_cases).unwrap();
    gate.update(wf.profile, wf.phase);
    assert_eq!(wf.phase, HddPhase::Dev);

    // Ya en DEV se habilita escritura en workspace.
    assert!(matches!(
        sec.evaluate(&ToolAction::WriteFile {
            path: Path::new("src/main.rs"),
            new_content: "fn main() {}",
        }),
        ActionDecision::Allow
    ));

    wf.advance_to_verify().unwrap();
    wf.mark_done().unwrap();
    assert_eq!(wf.phase, HddPhase::Done);

    // /design export opcional hacia docs/design/.
    let exported = export_design_to_repo(&paths, &ws.0, "prob-1").unwrap();
    assert!(exported.join("hammock-inbox.md").exists());
}

#[test]
fn hdd_backtrack_decide_pipeline_limit_and_escalation() {
    let mut wf = HddWorkflow::new("f1", HddProfile::Standard);
    assert!(wf.backtrack("fact invalidated", true).is_ok());
    assert_eq!(wf.phase, HddPhase::Diagnose);
    assert!(wf.discard_worktree_required);
    assert!(wf.spec_hash.is_none());

    wf.decide_no_build("no vale la pena").unwrap();
    assert_eq!(wf.phase, HddPhase::DecidedNoBuild);

    let mut pipe = CognitivePipeline::new();
    pipe.register_or_update("a", HddPhase::Dev).unwrap();
    pipe.register_or_update("b", HddPhase::Design).unwrap();
    assert!(matches!(
        pipe.register_or_update("c", HddPhase::Describe),
        Err(HddError::PipelineFull(_))
    ));
    assert_eq!(pipe.active_count(), MAX_COGNITIVE_FLOWS);

    let hint = suggest_hdd_escalation(
        HddProfile::Fast,
        &[PathBuf::from("src/auth/login.rs")],
        &DefaultProtectedZones,
    )
    .expect("escalation");
    assert_eq!(hint.recommended_profile, HddProfile::Deep);
}
