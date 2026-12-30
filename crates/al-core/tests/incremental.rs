use al_core::{
    DeclarationAddress, FunctionAddress, affected_declarations, load_project, project_snapshot,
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
