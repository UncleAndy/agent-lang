use al_core::{
    DeclarationAddress, FunctionAddress, affected_declarations, load_project,
    load_project_incremental, project_snapshot,
};
use std::collections::BTreeSet;
use std::path::Path;

#[test]
fn callback_changes_invalidate_transitive_callers() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&root).unwrap();
    let snapshot = project_snapshot(&project).unwrap();
    let changed = DeclarationAddress::Function(FunctionAddress {
        module_path: "filters".into(),
        function: "high".into(),
    });
    let affected = affected_declarations(&snapshot, &BTreeSet::from([changed.clone()]));
    assert!(affected.contains(&changed));
    assert!(
        affected.contains(&DeclarationAddress::Function(FunctionAddress {
            module_path: "alerts".into(),
            function: "count_high".into(),
        }))
    );
    assert!(
        affected.contains(&DeclarationAddress::Function(FunctionAddress {
            module_path: "alerts".into(),
            function: "run".into(),
        }))
    );
}

#[test]
fn nested_return_callback_is_indexed_as_a_dependency() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("src");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::write(
        root.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.1\"\nsources = [\"src\"]\n",
    )
    .unwrap();
    std::fs::write(
        source.join("a.al"),
        "agentlang 0.1;\nmodule a;\nfn count(values: List<U64>) -> Nat !pure { return core::len(core::filter(values, &b::positive)); }\n",
    )
    .unwrap();
    std::fs::write(
        source.join("b.al"),
        "agentlang 0.1;\nmodule b;\nfn positive(value: U64) -> Bool !pure { return true; }\n",
    )
    .unwrap();
    let project = load_project(root.path()).unwrap();
    let snapshot = project_snapshot(&project).unwrap();
    let target = DeclarationAddress::Function(FunctionAddress {
        module_path: "b".into(),
        function: "positive".into(),
    });
    let caller = DeclarationAddress::Function(FunctionAddress {
        module_path: "a".into(),
        function: "count".into(),
    });
    assert!(snapshot.reverse_dependencies[&target].contains(&caller));
    assert!(affected_declarations(&snapshot, &BTreeSet::from([target.clone()])).contains(&caller));
    assert!(snapshot.callback_slots.iter().any(|slot| {
        slot.target == "b::positive"
            && slot.call_site.function
                == FunctionAddress {
                    module_path: "a".into(),
                    function: "count".into(),
                }
    }));
}

#[test]
fn record_type_changes_invalidate_typed_functions_and_callers() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("src");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::write(
        root.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.1\"\nsources = [\"src\"]\n",
    )
    .unwrap();
    std::fs::write(
        source.join("model.al"),
        "agentlang 0.1;\nmodule model;\nrecord Entry { active: Bool }\n",
    )
    .unwrap();
    std::fs::write(
        source.join("rules.al"),
        "agentlang 0.1;\nmodule rules;\nfn visible(entry: model::Entry) -> Bool !pure { return entry.active; }\n",
    )
    .unwrap();
    std::fs::write(
        source.join("app.al"),
        "agentlang 0.1;\nmodule app;\nfn allow(entry: model::Entry) -> Bool !pure { @visible: Bool = rules::visible(entry); return @visible; }\n",
    )
    .unwrap();

    let project = load_project(root.path()).unwrap();
    let snapshot = project_snapshot(&project).unwrap();
    let changed = DeclarationAddress::Type(al_core::TypeAddress {
        module_path: "model".into(),
        type_name: "Entry".into(),
    });
    let affected = affected_declarations(&snapshot, &BTreeSet::from([changed.clone()]));

    let expected = BTreeSet::from([
        changed,
        DeclarationAddress::Function(FunctionAddress {
            module_path: "rules".into(),
            function: "visible".into(),
        }),
        DeclarationAddress::Function(FunctionAddress {
            module_path: "app".into(),
            function: "allow".into(),
        }),
    ]);
    assert_eq!(affected, expected);
}

fn incremental_candidate_fixture() -> tempfile::TempDir {
    project_with_sources(
        "0.1",
        &[
            (
                "rules.al",
                "agentlang 0.1;\nmodule rules;\nfn positive(value: U64) -> Bool !pure { return true; }\n",
            ),
            (
                "app.al",
                "agentlang 0.1;\nmodule app;\nfn selected(values: List<U64>) -> List<U64> !pure { return core::filter(values, &rules::positive); }\n",
            ),
            (
                "caller.al",
                "agentlang 0.1;\nmodule caller;\nfn count(values: List<U64>) -> Nat !pure { return core::len(app::selected(values)); }\n",
            ),
        ],
    )
}

fn project_with_sources(version: &str, sources: &[(&str, &str)]) -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    let source_root = root.path().join("src");
    std::fs::create_dir_all(&source_root).unwrap();
    std::fs::write(
        root.path().join("AgentLang.toml"),
        format!("[project]\nlanguage = \"{version}\"\nsources = [\"src\"]\n"),
    )
    .unwrap();
    for (name, text) in sources {
        std::fs::write(source_root.join(name), text).unwrap();
    }
    root
}

fn domain_boundary_fixture() -> tempfile::TempDir {
    project_with_sources(
        "0.2",
        &[
            (
                "producer.al",
                "agentlang 0.2;\nmodule producer;\nfn one() -> U64 !pure { return 1u64; }\n",
            ),
            (
                "app.al",
                "agentlang 0.2;\nmodule app;\nfn run() -> U64 !pure { @value: U64 = producer::one(); return @value; }\n",
            ),
        ],
    )
}

fn effect_change_fixture() -> tempfile::TempDir {
    project_with_sources(
        "0.1",
        &[
            (
                "backend.al",
                "agentlang 0.1;\nmodule backend;\nexternal inspect() -> Text !{read(journal)} variable once;\nfn get() -> Text !{read(journal)} { @value: Text = inspect(); return @value; }\n",
            ),
            (
                "app.al",
                "agentlang 0.1;\nmodule app;\nfn report() -> Text !{read(backend::journal)} { @value: Text = backend::get(); return @value; }\n",
            ),
        ],
    )
}

fn contract_change_fixture() -> tempfile::TempDir {
    project_with_sources(
        "0.1",
        &[(
            "rules.al",
            "agentlang 0.1;\nmodule rules;\nfn positive(value: U64) -> Bool !pure ensures core::eq(result, true); { return true; }\n",
        )],
    )
}

fn replace_source(root: &Path, module: &str, before: &str, after: &str) {
    let path = root.join("src").join(format!("{module}.al"));
    let source = std::fs::read_to_string(&path).unwrap();
    assert!(source.contains(before));
    std::fs::write(path, source.replace(before, after)).unwrap();
}

fn assert_incremental_matches_full(root: &Path, base: &al_core::ProjectSnapshot) -> bool {
    let full = load_project(root);
    let incremental = load_project_incremental(root, base);
    let full_diagnostic = full
        .as_ref()
        .err()
        .and_then(al_core::Error::diagnostic)
        .cloned();
    let incremental_diagnostic = incremental
        .as_ref()
        .err()
        .and_then(al_core::Error::diagnostic)
        .cloned();
    assert_eq!(incremental.is_ok(), full.is_ok());
    assert_eq!(incremental_diagnostic, full_diagnostic);
    assert_eq!(
        incremental.as_ref().err().map(ToString::to_string),
        full.as_ref().err().map(ToString::to_string)
    );
    full.is_ok()
}

#[test]
fn incremental_validation_matches_full_check_for_transitive_callback_users() {
    let root = incremental_candidate_fixture();
    let base = load_project(root.path()).unwrap();
    let snapshot = project_snapshot(&base).unwrap();
    replace_source(root.path(), "rules", "value: U64", "value: Text");
    assert!(!assert_incremental_matches_full(root.path(), &snapshot));
}

#[test]
fn incremental_validation_matches_full_check_for_domain_boundary_change() {
    let root = domain_boundary_fixture();
    let base = load_project(root.path()).unwrap();
    let snapshot = project_snapshot(&base).unwrap();
    replace_source(
        root.path(),
        "producer",
        "!pure {",
        "!pure domain relational {",
    );
    assert!(!assert_incremental_matches_full(root.path(), &snapshot));
}

#[test]
fn incremental_validation_matches_full_check_for_effect_change() {
    let root = effect_change_fixture();
    let base = load_project(root.path()).unwrap();
    let snapshot = project_snapshot(&base).unwrap();
    replace_source(
        root.path(),
        "backend",
        "get() -> Text !{read(journal)}",
        "get() -> Text !pure",
    );
    assert!(!assert_incremental_matches_full(root.path(), &snapshot));
}

#[test]
fn incremental_validation_matches_full_check_for_changed_contract() {
    let root = contract_change_fixture();
    let base = load_project(root.path()).unwrap();
    let snapshot = project_snapshot(&base).unwrap();
    replace_source(
        root.path(),
        "rules",
        "ensures core::eq(result, true)",
        "ensures core::add(result, 1u64)",
    );
    assert!(!assert_incremental_matches_full(root.path(), &snapshot));
}

#[test]
fn incremental_validation_matches_full_acceptance_for_valid_transitive_callback_change() {
    let root = incremental_candidate_fixture();
    let base = load_project(root.path()).unwrap();
    let snapshot = project_snapshot(&base).unwrap();
    replace_source(
        root.path(),
        "rules",
        "return true;",
        "return core::gt(value, 1u64);",
    );
    assert!(assert_incremental_matches_full(root.path(), &snapshot));
}
