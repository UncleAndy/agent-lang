use std::process::{Command, Output};
fn al(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_al"))
        .args(args)
        .output()
        .unwrap()
}
#[test]
fn interface() {
    let help = al(&["--help"]);
    assert!(help.status.success());
    assert!(String::from_utf8(help.stdout).unwrap().contains("check"));
    let version = al(&["--version"]);
    assert!(version.status.success());
    assert!(
        String::from_utf8(version.stdout)
            .unwrap()
            .contains(env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(al(&["unknown"]).status.code(), Some(2));
}
#[test]
fn check_reports_a_project() {
    let temp = tempfile::tempdir().unwrap();
    std::fs::create_dir(temp.path().join("src")).unwrap();
    std::fs::write(
        temp.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.1\"\nsources = [\"src\"]\n",
    )
    .unwrap();
    std::fs::write(
        temp.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\n\nfn f() -> Unit !pure {\n    return unit;\n}\n",
    )
    .unwrap();
    let check = al(&["check", "--json", temp.path().to_str().unwrap()]);
    assert!(check.status.success(), "{:?}", check);
    let json: serde_json::Value = serde_json::from_slice(&check.stdout).unwrap();
    assert_eq!(json["schema"], 1);
    assert_eq!(json["level"], "partial-semantic");
    assert_eq!(json["modules"], 1);
}
#[test]
fn missing_manifest_is_an_error() {
    let out = al(&["modules", "/definitely/missing"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    assert!(
        String::from_utf8(out.stderr)
            .unwrap()
            .contains("missing AgentLang.toml")
    );
}
