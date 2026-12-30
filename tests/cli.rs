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
