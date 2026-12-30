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
