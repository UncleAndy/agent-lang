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
    fs::write(dir.path().join("a.hum"), "version = 1\nmodule = \"a\"\n[[note]]\ntarget = \"f\"\nlocale = \"en\"\nauthor = \"agent\"\ntitle = \"Function\"\nwhy = \"Returns unit.\"\nrevision = \"fnv1a64:0000000000000000\"\n").unwrap();
    let project = load_project(&dir.path().join("a.al")).unwrap();
    let warnings = validate_notes(&project, &load_notes(&project).unwrap());
    assert!(
        warnings
            .iter()
            .any(|warning| warning.contains("stale revision")),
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
    let warnings = validate_notes(&project, &notes);
    assert!(warnings.is_empty(), "{warnings:?}");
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

#[test]
fn referenced_module_changes_make_notes_stale() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.1\"\nsources = [\"src\"]\n",
    )
    .unwrap();
    std::fs::create_dir(dir.path().join("src")).unwrap();
    let source = dir.path().join("src");
    std::fs::write(
        source.join("a.al"),
        "agentlang 0.1;\nmodule a;\nfn run(value: U64) -> Bool !pure { return b::positive(value); }\n",
    )
    .unwrap();
    let helper = "agentlang 0.1;\nmodule b;\nfn positive(value: U64) -> Bool !pure { return core::gt(value, 0u64); }\n";
    std::fs::write(source.join("b.al"), helper).unwrap();

    let project = al_core::load_project(dir.path()).unwrap();
    let revision = al_core::project_semantic_revision(&project, "a").unwrap();
    std::fs::write(
        source.join("a.hum"),
        format!("version = 1\nmodule = \"a\"\n[[note]]\ntarget = \"run\"\nlocale = \"en\"\nauthor = \"agent\"\ntitle = \"Predicate\"\nwhy = \"Uses the shared predicate.\"\nrevision = \"{revision}\"\n"),
    )
    .unwrap();
    let notes = al_hum::load_notes(&project).unwrap();
    assert!(al_hum::validate_notes(&project, &notes).is_empty());

    std::fs::write(
        source.join("b.al"),
        helper.replace("core::gt(value, 0u64)", "core::ge(value, 1u64)"),
    )
    .unwrap();
    let changed_project = al_core::load_project(dir.path()).unwrap();
    let warnings = al_hum::validate_notes(&changed_project, &notes);
    assert!(
        warnings
            .iter()
            .any(|warning| warning == "stale revision a:run"),
        "{warnings:?}"
    );
}

#[test]
fn note_control_characters_are_reported() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("a.al");
    fs::write(
        &source,
        "agentlang 0.1;\nmodule a;\nfn f() -> Unit !pure { return unit; }\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("a.hum"),
        "version = 1\nmodule = \"a\"\n[[note]]\ntarget = \"f\"\nlocale = \"en\"\nauthor = \"agent\"\ntitle = \"Function\"\nwhy = \"bad\\u0000text\"\n",
    )
    .unwrap();
    let project = load_project(&source).unwrap();
    let notes = load_notes(&project).unwrap();
    let warnings = validate_notes(&project, &notes);
    assert!(
        warnings
            .iter()
            .any(|warning| warning.contains("control character")),
        "{warnings:?}"
    );
}

#[test]
fn claimed_revision_is_accepted_when_current() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.1\"\nsources = [\"src\"]\n",
    )
    .unwrap();
    std::fs::create_dir(dir.path().join("src")).unwrap();
    let source = "agentlang 0.1;\nmodule a;\n\nfn f() -> Unit !pure {\n    return unit;\n}\n";
    let source_path = dir.path().join("src/a.al");
    std::fs::write(&source_path, source).unwrap();
    let project = al_core::load_project(dir.path()).unwrap();
    let revision = al_core::project_semantic_revision(&project, "a").unwrap();
    std::fs::write(dir.path().join("src/a.hum"),format!("version = 1\nmodule = \"a\"\n[[note]]\ntarget = \"f\"\nlocale = \"en\"\nauthor = \"agent\"\ntitle = \"Function\"\nwhy = \"Returns unit.\"\nrevision = \"{revision}\"\n")).unwrap();
    let notes = al_hum::load_notes(&project).unwrap();
    let warnings = al_hum::validate_notes(&project, &notes);
    assert!(warnings.is_empty(), "{warnings:?}");
}

#[test]
fn note_metadata_rejects_newlines_while_explanation_allows_them() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("a.al");
    fs::write(
        &source,
        "agentlang 0.1;\nmodule a;\nfn f() -> Unit !pure { return unit; }\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("a.hum"),
        "version = 1\nmodule = \"a\"\n[[note]]\ntarget = \"f\"\nlocale = \"en\\n\"\nauthor = \"agent\"\ntitle = \"Function\"\nwhy = \"First line\\nSecond line\"\n",
    )
    .unwrap();
    let project = load_project(&source).unwrap();
    let notes = load_notes(&project).unwrap();
    let warnings = validate_notes(&project, &notes);
    assert!(
        warnings
            .iter()
            .any(|warning| warning.contains("control character")),
        "{warnings:?}"
    );
}

#[test]
fn explicit_anchor_rename_maps_a_note_to_the_declared_new_node() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("a.al");
    fs::write(
        &source,
        "agentlang 0.1;\nmodule a;\nfn id(x: Unit) -> Unit !pure { return x; }\nfn f() -> Unit !pure { @current: Unit = id(unit); return @current; }\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("a.hum"),
        "version = 1\nmodule = \"a\"\n[[note]]\ntarget = \"f/@old\"\nlocale = \"en\"\nauthor = \"human\"\ntitle = \"Current result\"\nwhy = \"The current node returns the value.\"\n\n[[rename]]\nfrom = \"f/@old\"\nto = \"f/@current\"\n",
    )
    .unwrap();
    let project = load_project(&source).unwrap();
    let notes = load_notes(&project).unwrap();
    assert_eq!(notes[0].target, "f/@current");
    assert!(
        validate_notes(&project, &notes)
            .iter()
            .all(|warning| !warning.contains("orphan"))
    );
}

#[test]
fn duplicate_anchor_rename_sources_are_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("a.al");
    fs::write(
        &source,
        "agentlang 0.1;\nmodule a;\nfn f() -> Unit !pure { return unit; }\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("a.hum"),
        "version = 1\nmodule = \"a\"\n[[rename]]\nfrom = \"f/@old\"\nto = \"f\"\n\n[[rename]]\nfrom = \"f/@old\"\nto = \"f\"\n",
    )
    .unwrap();
    let project = load_project(&source).unwrap();
    assert!(
        load_notes(&project)
            .unwrap_err()
            .to_string()
            .contains("duplicate anchor rename")
    );
}

#[test]
fn note_without_revision_uses_unverified_note_diagnostic() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("a.al");
    fs::write(
        &source,
        "agentlang 0.1;\nmodule a;\nfn f() -> Unit !pure { return unit; }\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("a.hum"),
        "version = 1\nmodule = \"a\"\n[[note]]\ntarget = \"f\"\nlocale = \"en\"\nauthor = \"agent\"\ntitle = \"Function\"\nwhy = \"Returns unit.\"\n",
    )
    .unwrap();
    let project = load_project(&source).unwrap();
    let warnings = validate_notes(&project, &load_notes(&project).unwrap());
    assert!(
        warnings
            .iter()
            .any(|warning| warning == "unverified note a:f")
    );
}
