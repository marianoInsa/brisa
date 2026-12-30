use brisa_learn::{
    audit_comment_hygiene, deterministic_rule_from_comment_finding, find_occurrences,
    validate_skill_content, DeterministicRuleKind, LearnError, RatchetEscalator, RatchetLevel,
    RatchetProposalPayload, RatchetStatus, RatchetTrigger,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "brisa-learn-w3-ratchet-{prefix}-{}-{}",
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

fn write_bad_workspace(workspace: &Path) {
    fs::create_dir_all(workspace.join("src")).unwrap();
    fs::write(
        workspace.join("src").join("bad.rs"),
        "fn a() { foo.unwrap(); }\nfn b() { bar.unwrap(); }\n",
    )
    .unwrap();
    fs::create_dir_all(workspace.join(".git")).unwrap();
    fs::write(
        workspace.join(".git").join("config"),
        "[core]\n\t# unwrap() example\n",
    )
    .unwrap();
    fs::write(workspace.join(".env"), "SECRET=unwrap()\n").unwrap();
    fs::create_dir_all(workspace.join("certs")).unwrap();
    fs::write(workspace.join("certs").join("server.pem"), "unwrap()\n").unwrap();
    fs::create_dir_all(workspace.join("assets")).unwrap();
    fs::write(workspace.join("assets").join("blob.bin"), b"\0unwrap()\x01").unwrap();
    fs::create_dir_all(workspace.join("node_modules")).unwrap();
    fs::write(workspace.join("node_modules").join("x.js"), "unwrap()\n").unwrap();
}

fn trigger(mechanizable: bool, anti_pattern: &str) -> RatchetTrigger {
    let mut trigger = RatchetTrigger::new(
        "unwrap",
        anti_pattern,
        "No uses unwrap() en producción",
        "Correcciones recurrentes por unwrap",
        mechanizable,
    );
    trigger.created_at_ms = 1_700_000_000_000;
    trigger.triggers = vec!["unwrap".into()];
    trigger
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
                let bytes = fs::read(&path).unwrap();
                out.push(format!("{rel}:{}", bytes.len()));
            }
        }
    }
    let mut out = Vec::new();
    walk(root, root, &mut out);
    out
}

#[test]
fn search_and_cleanup_order_ignore_git_sensitive_and_binary_files() {
    let tmp = TempDirGuard::new("search");
    let workspace = tmp.0.join("workspace");
    let data = tmp.0.join("data");
    write_bad_workspace(&workspace);
    fs::create_dir_all(&data).unwrap();

    let occurrences = find_occurrences(&workspace, "unwrap()", Some(&data)).unwrap();
    assert_eq!(occurrences.len(), 2);
    assert!(occurrences
        .iter()
        .all(|occurrence| occurrence.path == "src/bad.rs"));
    assert_eq!(occurrences[0].line, 1);
    assert_eq!(occurrences[1].line, 2);

    let mut escalator = RatchetEscalator::new(&workspace).with_brisa_data_dir(&data);
    let mut input = trigger(true, "unwrap()");
    input.rule_kind = Some(DeterministicRuleKind::Linter);
    let proposals = escalator.propose(&input).unwrap();
    assert_eq!(proposals.len(), 2);
    assert_eq!(proposals[0].level, RatchetLevel::CleanupOrder);
    assert_eq!(proposals[1].level, RatchetLevel::DeterministicRule);
    assert!(proposals
        .iter()
        .all(|proposal| proposal.status == RatchetStatus::Pending));
    match &proposals[0].payload {
        RatchetProposalPayload::CleanupOrder(cleanup) => {
            assert_eq!(cleanup.occurrences.len(), 2);
            assert!(!cleanup.truncated);
            assert!(cleanup
                .occurrences
                .iter()
                .all(|occurrence| occurrence.path == "src/bad.rs"));
        }
        other => panic!("payload inesperado: {other:?}"),
    }
    match &proposals[1].payload {
        RatchetProposalPayload::DeterministicRule(rule) => {
            assert_eq!(rule.kind, DeterministicRuleKind::Linter);
            assert_eq!(rule.tokens_per_turn, 0);
        }
        other => panic!("payload inesperado: {other:?}"),
    }
}

#[test]
fn skill_draft_is_only_proposed_for_non_mechanizable_lessons() {
    let tmp = TempDirGuard::new("levels");
    let workspace = tmp.0.join("workspace");
    fs::create_dir_all(&workspace).unwrap();
    let mut escalator = RatchetEscalator::new(&workspace);

    let mechanizable = escalator.propose(&trigger(true, "unwrap()")).unwrap();
    assert_eq!(mechanizable.len(), 1);
    assert_eq!(mechanizable[0].level, RatchetLevel::DeterministicRule);
    assert!(matches!(
        mechanizable[0].payload,
        RatchetProposalPayload::DeterministicRule(_)
    ));

    let non_mechanizable = escalator.propose(&trigger(false, "unwrap()")).unwrap();
    assert_eq!(non_mechanizable.len(), 1);
    assert_eq!(non_mechanizable[0].level, RatchetLevel::SkillDraft);
    match &non_mechanizable[0].payload {
        RatchetProposalPayload::SkillDraft(draft) => {
            assert!(draft.skill_md.contains("## Regla"));
            assert!(validate_skill_content(&draft.skill_md, true).is_ok());
        }
        other => panic!("payload inesperado: {other:?}"),
    }

    let workspace2 = tmp.0.join("workspace2");
    write_bad_workspace(&workspace2);
    let mut escalator2 = RatchetEscalator::new(&workspace2);
    let ladder = escalator2.propose(&trigger(false, "unwrap()")).unwrap();
    assert_eq!(
        ladder
            .iter()
            .map(|proposal| proposal.level)
            .collect::<Vec<_>>(),
        vec![RatchetLevel::CleanupOrder, RatchetLevel::SkillDraft]
    );
}

#[test]
fn hitl_approval_is_explicit_and_never_writes_repository_files() {
    let tmp = TempDirGuard::new("hitl");
    let workspace = tmp.0.join("workspace");
    write_bad_workspace(&workspace);
    let before = snapshot_files(&workspace);

    let mut escalator = RatchetEscalator::new(&workspace);
    let proposals = escalator.propose(&trigger(true, "unwrap()")).unwrap();
    assert_eq!(proposals.len(), 2);
    assert!(escalator.decisions().is_empty());
    assert!(escalator
        .proposals()
        .iter()
        .all(|proposal| proposal.status == RatchetStatus::Pending));
    assert_eq!(snapshot_files(&workspace), before);

    let cleanup_id = proposals[0].id.clone();
    let rule_id = proposals[1].id.clone();
    let decision = escalator.approve(&cleanup_id, 500).unwrap();
    assert!(decision.approved);
    assert!(matches!(
        decision.action,
        Some(RatchetProposalPayload::CleanupOrder(_))
    ));
    assert_eq!(
        escalator.proposal(&cleanup_id).unwrap().status,
        RatchetStatus::Approved
    );
    assert_eq!(escalator.decisions().len(), 1);
    assert_eq!(snapshot_files(&workspace), before);
    assert!(matches!(
        escalator.approve(&cleanup_id, 600),
        Err(LearnError::Validation(_))
    ));
    assert!(matches!(
        escalator.reject(&cleanup_id, 600),
        Err(LearnError::Validation(_))
    ));

    let rejected = escalator.reject(&rule_id, 700).unwrap();
    assert!(!rejected.approved);
    assert!(rejected.action.is_none());
    assert_eq!(
        escalator.proposal(&rule_id).unwrap().status,
        RatchetStatus::Rejected
    );
    assert_eq!(escalator.decisions().len(), 2);
    assert_eq!(snapshot_files(&workspace), before);
    assert!(matches!(
        escalator.approve("ratchet-missing", 800),
        Err(LearnError::NotFound(_))
    ));
}

#[test]
fn comment_hygiene_findings_escalate_to_static_rules() {
    let report =
        audit_comment_hygiene("// nunca debe persistirse una sesión vacía\nassert!(!empty);\n");
    let finding = report.findings.first().expect("finding");
    let rule = deterministic_rule_from_comment_finding(finding);
    assert_eq!(rule.kind, DeterministicRuleKind::ContractTest);
    assert_eq!(rule.tokens_per_turn, 0);
    assert!(rule.rule_content.contains("ratchet_comment_"));
    assert!(!rule.rule_content.contains("nunca debe persistirse"));

    let report = audit_comment_hygiene("// esto es solo formato de estilo\nlet x = 1;\n");
    let finding = report.findings.first().expect("finding");
    let rule = deterministic_rule_from_comment_finding(finding);
    assert_eq!(rule.kind, DeterministicRuleKind::Linter);
    assert_eq!(rule.tokens_per_turn, 0);
}

#[test]
fn three_level_ladder_is_ordered_pending_and_requires_hitl_without_writes() {
    let tmp = TempDirGuard::new("ladder3");
    let workspace = tmp.0.join("workspace");
    let data = tmp.0.join("data");
    write_bad_workspace(&workspace);
    fs::create_dir_all(&data).unwrap();
    let before = snapshot_files(&workspace);

    let mut escalator = RatchetEscalator::new(&workspace).with_brisa_data_dir(&data);
    let mut mechanizable = trigger(true, "unwrap()");
    mechanizable.rule_kind = Some(DeterministicRuleKind::Linter);
    let first = escalator.propose(&mechanizable).unwrap();
    assert_eq!(
        first
            .iter()
            .map(|proposal| proposal.level)
            .collect::<Vec<_>>(),
        vec![RatchetLevel::CleanupOrder, RatchetLevel::DeterministicRule]
    );
    assert!(first
        .iter()
        .all(|proposal| proposal.status == RatchetStatus::Pending));
    assert!(escalator.decisions().is_empty());
    assert_eq!(snapshot_files(&workspace), before);

    let second = escalator.propose(&trigger(false, "unwrap()")).unwrap();
    assert_eq!(
        second
            .iter()
            .map(|proposal| proposal.level)
            .collect::<Vec<_>>(),
        vec![RatchetLevel::CleanupOrder, RatchetLevel::SkillDraft]
    );
    assert_eq!(
        escalator
            .proposals()
            .iter()
            .map(|proposal| proposal.level)
            .collect::<Vec<_>>(),
        vec![
            RatchetLevel::CleanupOrder,
            RatchetLevel::DeterministicRule,
            RatchetLevel::SkillDraft
        ]
    );
    assert!(escalator
        .proposals()
        .iter()
        .all(|proposal| proposal.status == RatchetStatus::Pending));
    assert_eq!(snapshot_files(&workspace), before);

    let ids: Vec<String> = escalator
        .proposals()
        .iter()
        .map(|proposal| proposal.id.clone())
        .collect();
    let cleanup = escalator.approve(&ids[0], 100).unwrap();
    assert!(matches!(
        cleanup.action,
        Some(RatchetProposalPayload::CleanupOrder(_))
    ));
    let rule = escalator.reject(&ids[1], 200).unwrap();
    assert!(!rule.approved);
    assert!(rule.action.is_none());
    let skill = escalator.approve(&ids[2], 300).unwrap();
    assert!(matches!(
        skill.action,
        Some(RatchetProposalPayload::SkillDraft(_))
    ));
    assert_eq!(escalator.decisions().len(), 3);
    assert!(matches!(
        escalator.approve(&ids[0], 400),
        Err(LearnError::Validation(_))
    ));
    assert_eq!(snapshot_files(&workspace), before);
}

#[test]
fn deterministic_rule_never_interpolates_shell_or_quotes() {
    let tmp = TempDirGuard::new("shell-injection");
    let workspace = tmp.0.join("workspace");
    fs::create_dir_all(&workspace).unwrap();
    let mut escalator = RatchetEscalator::new(&workspace);
    let mut input = RatchetTrigger::new(
        "$(touch /tmp/pwn) `id`",
        "no-existe",
        "Evita \"comillas\"; $(touch /tmp/pwn) `id`",
        "inyección",
        true,
    );
    input.rule_kind = Some(DeterministicRuleKind::Hook);
    let proposals = escalator.propose(&input).unwrap();
    assert_eq!(proposals.len(), 1);
    match &proposals[0].payload {
        RatchetProposalPayload::DeterministicRule(rule) => {
            assert!(!rule.rule_content.contains("$(touch"));
            assert!(!rule.rule_content.contains('`'));
            assert!(!rule.rule_content.contains("/tmp/pwn"));
            assert!(!rule.rule_content.contains("Evita"));
            assert_eq!(rule.tokens_per_turn, 0);
        }
        other => panic!("payload inesperado: {other:?}"),
    }
    for kind in [
        DeterministicRuleKind::Linter,
        DeterministicRuleKind::ContractTest,
    ] {
        input.rule_kind = Some(kind);
        let mut esc = RatchetEscalator::new(&workspace);
        let proposals = esc.propose(&input).unwrap();
        match &proposals[0].payload {
            RatchetProposalPayload::DeterministicRule(rule) => {
                assert!(!rule.rule_content.contains("$(touch"));
                assert!(!rule.rule_content.contains("/tmp/pwn"));
            }
            other => panic!("payload inesperado: {other:?}"),
        }
    }
    let mut control = RatchetTrigger::new("ok", "x", "regla\x00", "x", true);
    control.created_at_ms = 1;
    assert!(escalator.propose(&control).is_err());
}

#[test]
fn search_ignores_nested_data_dir_ssh_and_credentials() {
    let tmp = TempDirGuard::new("sensitive");
    let workspace = tmp.0.join("workspace");
    let data = workspace.join("data");
    fs::create_dir_all(&data).unwrap();
    fs::create_dir_all(workspace.join(".ssh")).unwrap();
    fs::create_dir_all(workspace.join(".aws")).unwrap();
    fs::create_dir_all(workspace.join("config")).unwrap();
    fs::create_dir_all(workspace.join("src")).unwrap();
    fs::write(workspace.join("src/ok.rs"), "let bad = PATTERN;\n").unwrap();
    fs::write(data.join("leak.rs"), "PATTERN\n").unwrap();
    fs::write(workspace.join(".ssh/id_rsa"), "PATTERN\n").unwrap();
    fs::write(workspace.join(".aws/credentials"), "PATTERN\n").unwrap();
    fs::write(workspace.join("config/credentials.json"), "PATTERN\n").unwrap();
    fs::write(workspace.join(".env.local"), "PATTERN\n").unwrap();
    let occurrences = find_occurrences(&workspace, "PATTERN", Some(&data)).unwrap();
    assert_eq!(occurrences.len(), 1);
    assert_eq!(occurrences[0].path, "src/ok.rs");
}
