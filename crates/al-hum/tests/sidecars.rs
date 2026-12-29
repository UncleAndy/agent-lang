use al_core::load_project;
use al_hum::{load_notes, validate_notes};
use std::fs;

#[test]
fn attaches_same_stem_note_by_explicit_node_anchor() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("example.al"), "agentlang 0.1;\nmodule example;\nfn identity(x: Unit) -> Unit !pure { return x; }\nfn f() -> Unit !pure { @output: Unit = identity(unit); return @output; }\n").unwrap();
    fs::write(dir.path().join("example.hum"), "version = 1\nmodule = \"example\"\n[[note]]\ntarget = \"f/@output\"\nlocale = \"ru\"\nauthor = \"agent\"\ntitle = \"Сохранить результат\"\nwhy = \"Дальше возвращаем это значение.\"\n").unwrap();
    let project = load_project(&dir.path().join("example.al")).unwrap();
    let notes = load_notes(&project).unwrap();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].target, "f/@output");
    assert_eq!(notes[0].title, "Сохранить результат");
    assert_eq!(notes[0].module, "example");
}

#[test]
fn orphaned_note_is_reported_without_affecting_project_check() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("a.al"),
        "agentlang 0.1;\nmodule a;\nfn f() -> Unit !pure { return unit; }\n",
    )
    .unwrap();
    fs::write(dir.path().join("a.hum"), "version = 1\nmodule = \"a\"\n[[note]]\ntarget = \"f/@missing\"\nlocale = \"en\"\nauthor = \"agent\"\ntitle = \"Old node\"\nwhy = \"Previously existed.\"\n").unwrap();
    let project = load_project(&dir.path().join("a.al")).unwrap();
    let warnings = validate_notes(&project, &load_notes(&project).unwrap());
    assert!(
        warnings.iter().any(|warning| warning.contains("orphan")),
        "{warnings:?}"
    );
    load_project(&dir.path().join("a.al")).unwrap();
}

#[test]
fn claimed_revision_is_not_silently_trusted() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("a.al"),
        "agentlang 0.1;\nmodule a;\nfn f() -> Unit !pure { return unit; }\n",
    )
    .unwrap();
    fs::write(dir.path().join("a.hum"), "version = 1\nmodule = \"a\"\n[[note]]\ntarget = \"f\"\nlocale = \"en\"\nauthor = \"agent\"\ntitle = \"Function\"\nwhy = \"Returns unit.\"\nrevision = \"fabricated\"\n").unwrap();
    let project = load_project(&dir.path().join("a.al")).unwrap();
    let warnings = validate_notes(&project, &load_notes(&project).unwrap());
    assert!(
        warnings
            .iter()
            .any(|warning| warning.contains("unverified revision")),
        "{warnings:?}"
    );
}

#[test]
fn split_alerts_explanations_follow_the_moved_function() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&root).unwrap();
    let notes = load_notes(&project).unwrap();
    assert!(
        notes
            .iter()
            .any(|note| note.module == "filters" && note.target == "high")
    );
    assert!(
        notes
            .iter()
            .any(|note| note.module == "alerts" && note.target == "count_high")
    );
    assert!(
        validate_notes(&project, &notes)
            .iter()
            .all(|warning| warning.contains("unverified"))
    );
}

#[test]
fn malformed_sidecar_does_not_break_semantic_load() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("a.al");
    fs::write(
        &source,
        "agentlang 0.1;\nmodule a;\nfn f() -> Unit !pure { return unit; }\n",
    )
    .unwrap();
    fs::write(dir.path().join("a.hum"), "version = [broken").unwrap();
    let project = load_project(&source).unwrap();
    assert!(
        load_notes(&project)
            .unwrap_err()
            .to_string()
            .contains("invalid note")
    );
    load_project(&source).unwrap();
}

#[test]
fn duplicate_anchor_and_locale_produce_a_warning() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&root).unwrap();
    let mut notes = load_notes(&project).unwrap();
    notes.push(al_hum::Note {
        module: "filters".into(),
        target: "high".into(),
        locale: "ru".into(),
        author: "agent".into(),
        title: "Duplicate".into(),
        why: "Other".into(),
        revision: None,
    });
    assert!(
        validate_notes(&project, &notes)
            .iter()
            .any(|warning| warning.contains("duplicate"))
    );
}
