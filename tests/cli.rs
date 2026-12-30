use std::process::Command;

#[test]
fn version_and_invalid_arguments() {
    let run = |arg| {
        Command::new(env!("CARGO_BIN_EXE_mendlan"))
            .arg(arg)
            .output()
            .unwrap()
    };
    let version = run("--version");
    assert!(version.status.success());
    assert!(
        String::from_utf8(version.stdout)
            .unwrap()
            .contains(env!("CARGO_PKG_VERSION"))
    );
    assert!(!run("--unknown").status.success());
}

#[test]
fn invalid_window_is_rejected_before_connecting() {
    for hours in ["0", "721", "-1", "1;echo"] {
        let out = Command::new(env!("CARGO_BIN_EXE_mendlan"))
            .args(["connect", "127.0.0.1:1", "--hours", hours])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2));
        assert!(out.stdout.is_empty());
    }
}

#[test]
fn maintenance_timeout_is_bounded() {
    for value in ["0", "86401", "unlimited"] {
        let result = Command::new(env!("CARGO_BIN_EXE_mendlan"))
            .args(["maintain", "127.0.0.1:0", "--timeout", value])
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(2));
    }
}

#[test]
fn overwrite_requires_explicit_local_approval() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("original");
    std::fs::write(&target, b"keep").unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_mendlan"))
        .args(["download", "127.0.0.1:1"])
        .arg(&target)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("overwrite declined"));
    assert_eq!(std::fs::read(target).unwrap(), b"keep");
}
