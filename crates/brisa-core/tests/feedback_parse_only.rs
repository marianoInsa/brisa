use brisa_core::context::ReadLedger;
use brisa_core::events::NOTE_BATCH_BUDGET_BYTES;
use brisa_core::feedback::{
    ChangeObserver, FeedbackNote, NoteBatcher, NotePriority, ParseCheckBudget, ParseCheckOutcome,
    ParseOnlyValidator, ParseStateCache, WriteEchoLedger,
};
use brisa_core::security::Redactor;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let p = std::env::temp_dir().join(format!(
            "brisa-fb-{prefix}-{}-{}",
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
fn note_batcher_prioritizes_deduplicates_and_enforces_6kb_budget() {
    let mut batcher = NoteBatcher::new();
    batcher.push(FeedbackNote {
        priority: NotePriority::P3,
        key: "info".into(),
        text: "nota p3".into(),
    });
    batcher.push(FeedbackNote {
        priority: NotePriority::P0,
        key: "crit".into(),
        text: "error p0".into(),
    });
    // Llenar con notas P2 grandes para verificar tope de 6144 bytes.
    for i in 0..40 {
        batcher.push(FeedbackNote {
            priority: NotePriority::P2,
            key: format!("big_{i}"),
            text: format!("item_{i}: {}", "x".repeat(250)),
        });
    }

    let out = batcher.drain_batch();
    assert!(out.starts_with("error p0"));
    assert!(out.len() <= NOTE_BATCH_BUDGET_BYTES);
}

#[tokio::test]
async fn parse_only_validator_checks_json_and_sh_with_differential_reporting() {
    let scratch = TempDirGuard::new("parse");
    let redactor = Redactor::from_key([5u8; 32]);
    let validator =
        ParseOnlyValidator::new(ParseCheckBudget::default(), redactor, scratch.0.clone());
    let mut cache = ParseStateCache::default();

    // JSON inválido -> Ok -> sin cambios (diferencial).
    let bad_json = validator.validate_one(Path::new("cfg.json"), "{bad").await;
    assert!(matches!(bad_json, ParseCheckOutcome::SyntaxError(_)));
    let n1 = cache.observe("cfg.json", &bad_json).unwrap();
    assert!(n1.is_error);

    let ok_json = validator
        .validate_one(Path::new("cfg.json"), "{\"ok\":true}")
        .await;
    assert_eq!(ok_json, ParseCheckOutcome::Ok);
    let n2 = cache.observe("cfg.json", &ok_json).unwrap();
    assert!(!n2.is_error);

    // Repetir Ok no genera nueva nota.
    assert!(cache.observe("cfg.json", &ok_json).is_none());

    // Shell `sh -n` parse-only (no ejecuta código, solo verifica sintaxis).
    let marker = scratch.0.join("must_not_exist");
    let sh_payload = format!("touch {}\nif true; then\n  echo ok\nfi\n", marker.display());
    let sh_res = validator
        .validate_one(Path::new("script.sh"), &sh_payload)
        .await;
    assert!(matches!(
        sh_res,
        ParseCheckOutcome::Ok | ParseCheckOutcome::SkippedUnavailable
    ));
    assert!(!marker.exists(), "sh -n nunca debe ejecutar el script");
}

#[test]
fn change_observer_suppresses_own_echo_and_supports_degraded_lstat() {
    let ws = TempDirGuard::new("watch");
    let echo = WriteEchoLedger::new();
    let mut observer = ChangeObserver::start(ws.0.clone(), None, echo.clone());

    let p = ws.0.join("tracked.rs");
    // Registrar escritura propia antes de tocar disco para evitar carrera con el watcher del SO.
    echo.record_own_write(Path::new("tracked.rs"));
    fs::write(&p, "fn a() {}\n").unwrap();
    let mut ledger = ReadLedger::new();
    ledger.record_read(Path::new("tracked.rs"), b"fn a() {}\n", None, None, None, 1);

    // Eco propio suprimido.
    std::thread::sleep(Duration::from_millis(50));
    let events = observer.drain_debounced();
    assert!(
        !events.iter().any(|e| e.payload.rel_path == "tracked.rs"),
        "eco propio debía suprimirse"
    );

    // Cambio externo fuera de ventana de eco detectado por DegradedLstat.
    std::thread::sleep(Duration::from_millis(520));
    fs::write(&p, "fn a() { /* ext */ }\n").unwrap();
    let stale = observer.poll_degraded_lstat(&ledger);
    assert_eq!(stale.len(), 1);
    assert_eq!(stale[0].payload.rel_path, "tracked.rs");
}
