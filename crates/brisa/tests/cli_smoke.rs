use std::process::Command;

#[test]
fn cli_version_and_help_succeed() {
    let bin = env!("CARGO_BIN_EXE_brisa");

    let ver = Command::new(bin)
        .arg("--version")
        .output()
        .expect("version");
    assert!(ver.status.success());
    let stdout = String::from_utf8_lossy(&ver.stdout);
    assert!(stdout.starts_with("brisa "));

    let help = Command::new(bin).arg("--help").output().expect("help");
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).contains("--idle-probe"));

    let json = Command::new(bin).arg("--json").output().expect("json");
    assert!(json.status.success());
    assert!(String::from_utf8_lossy(&json.stdout).contains("\"schema_version\":1"));

    let plain = Command::new(bin).arg("--plain").output().expect("plain");
    assert!(plain.status.success());
    assert!(String::from_utf8_lossy(&plain.stdout).contains("bootstrap"));

    let probe = Command::new(bin)
        .args(["--idle-probe", "1"])
        .output()
        .expect("idle-probe");
    assert!(probe.status.success());

    let bad = Command::new(bin)
        .arg("--flag-inexistente")
        .output()
        .expect("bad flag");
    assert!(!bad.status.success());
}

#[cfg(target_os = "linux")]
#[test]
fn linux_internal_tdd_sandbox_enforces_readonly_tests() {
    let bin = env!("CARGO_BIN_EXE_brisa");
    let base = std::env::temp_dir().join(format!("brisa-cli-ll-{}", std::process::id()));
    let ro = base.join("tests");
    let rw = base.join("src");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&ro).unwrap();
    std::fs::create_dir_all(&rw).unwrap();
    let test_file = ro.join("t.rs");
    let src_file = rw.join("lib.rs");
    std::fs::write(&test_file, "#[test] fn t() {}\n").unwrap();
    std::fs::write(&src_file, "pub fn f() {}\n").unwrap();

    let ro_attempt = Command::new(bin)
        .args([
            "--internal-tdd-sandbox",
            "--ro",
            ro.to_str().unwrap(),
            "--rw",
            rw.to_str().unwrap(),
            "--",
            "sh",
            "-c",
            &format!("echo hack >> {}", test_file.display()),
        ])
        .output()
        .expect("sandbox ro");
    assert!(!ro_attempt.status.success());
    assert_eq!(
        std::fs::read_to_string(&test_file).unwrap(),
        "#[test] fn t() {}\n"
    );

    let rw_attempt = Command::new(bin)
        .args([
            "--internal-tdd-sandbox",
            "--ro",
            ro.to_str().unwrap(),
            "--rw",
            rw.to_str().unwrap(),
            "--",
            "sh",
            "-c",
            &format!("echo ok >> {}", src_file.display()),
        ])
        .output()
        .expect("sandbox rw");
    assert!(rw_attempt.status.success());
    let _ = std::fs::remove_dir_all(&base);
}
