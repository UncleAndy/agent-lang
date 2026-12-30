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
