use al_core::load_project;
use std::fs;
use std::path::Path;

fn fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("src")).unwrap();
    dir
}

fn write_manifest(dir: &Path, sources: &str, entry: Option<&str>) {
    let entry = entry.map(|e| format!("\nentry = \"{e}\"")).unwrap_or_default();
    fs::write(dir.join("AgentLang.toml"), format!("[project]\nlanguage = \"0.1\"\nsources = [{sources}]{entry}\n")).unwrap();
}

fn source(dir: &Path, file: &str, name: &str) {
    fs::write(dir.join(file), format!("agentlang 0.1;\nmodule {name};\n\nfn f() -> Unit !pure {{\n    return unit;\n}}\n")).unwrap();
}

#[test]
fn loads_multiple_modules() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    source(dir.path(), "src/a.al", "lib::a"); source(dir.path(), "src/b.al", "b");
    let project = load_project(dir.path()).unwrap();
    assert_eq!(project.modules.len(), 2);
    assert_eq!(project.entry, None);
    assert!(project.modules["lib::a"].path.ends_with(Path::new("src/a.al")));
}

#[test]
fn manifest_resolution_and_entry_are_checked() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", Some("a::f"));
    source(dir.path(), "src/a.al", "a");
    assert_eq!(load_project(dir.path()).unwrap().entry, Some("a::f".to_owned()));
    let missing = fixture();
    write_manifest(missing.path(), "\"src\"", Some("a::missing"));
    source(missing.path(), "src/a.al", "a");
    assert!(load_project(missing.path()).unwrap_err().to_string().contains("entry function"));
}

#[test]
fn duplicate_and_unsafe_source_are_rejected() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    source(dir.path(), "src/a.al", "a"); source(dir.path(), "src/b.al", "a");
    assert!(load_project(dir.path()).unwrap_err().to_string().contains("duplicate module"));
    for bad in ["\"../src\"", "\"missing\"", "\"/\""] {
        let dir = fixture();
        write_manifest(dir.path(), bad, None);
        assert!(load_project(dir.path()).is_err(), "{bad}");
    }
}

#[cfg(unix)]
#[test]
fn symlink_source_is_rejected() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join("out.al"), "agentlang 0.1;\nmodule outside;\n").unwrap();
    std::os::unix::fs::symlink(outside.path().join("out.al"), dir.path().join("src/out.al")).unwrap();
    assert!(load_project(dir.path()).unwrap_err().to_string().contains("symlink"));
}

#[test]
fn rejects_unsupported_language_and_bad_sources() {
    let dir = fixture();
    fs::write(dir.path().join("AgentLang.toml"), "[project]\nlanguage = \"0.2\"\nsources = [\"src\"]\n").unwrap();
    assert!(load_project(dir.path()).unwrap_err().to_string().contains("unsupported"));
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/bad.al"), "agentlang 0.1;\nmodule bad;\nfn unfinished() -> Unit !pure {\n").unwrap();
    assert!(load_project(dir.path()).unwrap_err().to_string().contains("syntax"));
}

#[test]
fn loads_published_examples_structurally() {
    for file in ["alerts", "euclid", "order", "peak"] {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/v0.1/examples");
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("src")).unwrap();
        fs::copy(root.join(format!("{file}.al")), dir.path().join("src/example.al")).unwrap();
        write_manifest(dir.path(), "\"src\"", None);
        let project = load_project(dir.path()).unwrap();
        assert_eq!(project.modules.len(), 1);
    }
}
