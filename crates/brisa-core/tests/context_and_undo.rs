use brisa_core::context::{
    build_log_preview, estimate_tokens, extract_outline, fold_aged_tool_output, search_workspace,
    should_compact, ReadLedger, ReadOutcome, SearchQuery, StaleWriteError,
};
use brisa_core::security::Redactor;
use brisa_core::tdd::manifest::sha256_hex;
use brisa_core::undo::{FileDeltaSnapshot, FileSnapshot, UndoQuotaConfig, UndoStore};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let p = std::env::temp_dir().join(format!(
            "brisa-cu-{prefix}-{}-{}",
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

#[test]
fn read_ledger_blocks_blind_and_stale_writes_and_skips_unchanged_reads() {
    let mut ledger = ReadLedger::new();
    let p = Path::new("src/lib.rs");
    let v1 = b"pub fn a() {}\npub fn b() {}\n";

    // Sobreescritura ciega bloqueada.
    assert_eq!(
        ledger.verify_before_write(p, v1, true),
        Err(StaleWriteError::BlindOverwrite {
            path: "src/lib.rs".into()
        })
    );

    assert!(matches!(
        ledger.record_read(p, v1, None, None, None, 1),
        ReadOutcome::Fresh { .. }
    ));
    assert!(matches!(
        ledger.record_read(p, v1, None, Some(1), Some(2), 2),
        ReadOutcome::Unchanged { last_turn: 1, .. }
    ));
    assert!(ledger.verify_before_write(p, v1, true).is_ok());

    // Modificación externa detectada.
    let v2 = b"pub fn a() {}\npub fn b_ext() {}\n";
    assert_eq!(
        ledger.verify_before_write(p, v2, true),
        Err(StaleWriteError::StaleRead {
            path: "src/lib.rs".into(),
            recorded_turn: 1
        })
    );
}

#[test]
fn outline_search_and_folding_work_without_heavy_deps() {
    let ws = TempDirGuard::new("ctx");
    fs::create_dir_all(ws.0.join("src")).unwrap();
    let rs_src =
        "// comentario\npub struct Engine {\n    pub n: usize,\n}\npub async fn run_loop() {}\n";
    fs::write(ws.0.join("src/engine.rs"), rs_src).unwrap();
    fs::write(ws.0.join(".env"), "API_KEY=secret_run_loop\n").unwrap();
    fs::write(ws.0.join("bin.dat"), b"run_loop\0binary").unwrap();

    let items = extract_outline(Path::new("src/engine.rs"), rs_src);
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].name, "Engine");
    assert_eq!(items[1].name, "run_loop");

    let redactor = Redactor::from_key([3u8; 32]);
    let hits = search_workspace(&ws.0, None, &SearchQuery::new("run_loop"), &redactor).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].path, "src/engine.rs");

    let folded = fold_aged_tool_output("read_file", &"x\n".repeat(200), 4, 40);
    assert!(folded.starts_with("[folded read_file: age=4"));
    let preview = build_log_preview(
        &format!("start\n{}\nERROR: boom\nend", "ok\n".repeat(80)),
        Some("/tmp/full.log"),
        250,
    );
    assert!(preview.contains("ERROR: boom"));
    assert!(should_compact(estimate_tokens(&"a".repeat(4000)), 1000, 80));
}

#[test]
fn cas_undo_redo_restore_leaves_git_intact_and_enforces_25mib_limit() {
    let ws = TempDirGuard::new("undo-ws");
    let data = TempDirGuard::new("undo-data");

    // Inicializar repo git real para comprobar integridad de .git/index y git status.
    assert!(Command::new("git")
        .args(["init", "-q"])
        .current_dir(&ws.0)
        .status()
        .unwrap()
        .success());
    fs::write(ws.0.join("app.txt"), "v1\n").unwrap();
    assert!(Command::new("git")
        .args(["add", "app.txt"])
        .current_dir(&ws.0)
        .status()
        .unwrap()
        .success());

    let git_idx_before = sha256_hex(&fs::read(ws.0.join(".git/index")).unwrap());
    let git_status_before = Command::new("git")
        .args(["--no-optional-locks", "status", "--porcelain"])
        .current_dir(&ws.0)
        .output()
        .unwrap()
        .stdout;

    let store = UndoStore::for_workspace(&data.0, &ws.0, UndoQuotaConfig::default()).unwrap();

    // Turno 1: modifica app.txt v1 -> v2 y crea new.txt.
    let (b_app, _) = store.snapshot_bytes(Some(b"v1\n")).unwrap();
    let (a_app, _) = store.snapshot_bytes(Some(b"v2\n")).unwrap();
    let (b_new, _) = store.snapshot_bytes(None).unwrap();
    let (a_new, _) = store.snapshot_bytes(Some(b"nuevo\n")).unwrap();
    fs::write(ws.0.join("app.txt"), "v2\n").unwrap();
    fs::write(ws.0.join("new.txt"), "nuevo\n").unwrap();
    let (t1, _) = store
        .record_turn(
            "turno 1",
            vec![
                FileDeltaSnapshot {
                    rel_path: "app.txt".into(),
                    before: b_app,
                    after: a_app,
                },
                FileDeltaSnapshot {
                    rel_path: "new.txt".into(),
                    before: b_new,
                    after: a_new,
                },
            ],
        )
        .unwrap();
    assert_eq!(t1, 1);

    // Turno 2: modifica app.txt v2 -> v3.
    let (b_app2, _) = store.snapshot_bytes(Some(b"v2\n")).unwrap();
    let (a_app2, _) = store.snapshot_bytes(Some(b"v3\n")).unwrap();
    fs::write(ws.0.join("app.txt"), "v3\n").unwrap();
    let (t2, _) = store
        .record_turn(
            "turno 2",
            vec![FileDeltaSnapshot {
                rel_path: "app.txt".into(),
                before: b_app2,
                after: a_app2,
            }],
        )
        .unwrap();
    assert_eq!(t2, 2);

    // /undo revierte turno 2.
    store.undo(&ws.0).unwrap();
    assert_eq!(fs::read_to_string(ws.0.join("app.txt")).unwrap(), "v2\n");

    // /undo revierte turno 1 (borra new.txt y restaura v1).
    store.undo(&ws.0).unwrap();
    assert_eq!(fs::read_to_string(ws.0.join("app.txt")).unwrap(), "v1\n");
    assert!(!ws.0.join("new.txt").exists());
    let git_status_after_undo = Command::new("git")
        .args(["--no-optional-locks", "status", "--porcelain"])
        .current_dir(&ws.0)
        .output()
        .unwrap()
        .stdout;
    assert_eq!(git_status_before, git_status_after_undo);

    // /restore 2 regresa a v3.
    store.restore(&ws.0, 2).unwrap();
    assert_eq!(fs::read_to_string(ws.0.join("app.txt")).unwrap(), "v3\n");
    assert_eq!(fs::read_to_string(ws.0.join("new.txt")).unwrap(), "nuevo\n");

    // Verificar exclusión > 25 MiB con aviso.
    let big = vec![b'a'; (25 * 1024 * 1024) + 1];
    let (snap, warn) = store.snapshot_bytes(Some(&big)).unwrap();
    assert!(matches!(snap, FileSnapshot::ExcludedTooLarge { .. }));
    assert!(warn.is_some());

    // .git/index intacto y cero .brisa/ en el repo.
    let git_idx_after = sha256_hex(&fs::read(ws.0.join(".git/index")).unwrap());
    assert_eq!(git_idx_before, git_idx_after);
    assert!(!ws.0.join(".brisa").exists());
}
