use al_core::load_project;
use std::fs;
use std::path::Path;
use tempfile::TempDir;

fn project_fixture() -> TempDir {
    let directory = tempfile::tempdir().unwrap();
    fs::create_dir(directory.path().join("src")).unwrap();
    fs::write(
        directory.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.1\"\nsources = [\"src\"]\n",
    )
    .unwrap();
    directory
}

fn write_module(directory: &Path, file: &str, source: &str) {
    fs::write(directory.join("src").join(file), source).unwrap();
}

#[test]
fn renamed_callback_without_caller_update_reports_unresolved_symbol() {
    let directory = project_fixture();
    write_module(
        directory.path(),
        "alerts.al",
        "agentlang 0.1;\nmodule alerts;\nfn select(xs: List<U64>) -> List<U64> !pure { @kept: List<U64> = core::filter(xs, &filters::high); return @kept; }\n",
    );
    write_module(
        directory.path(),
        "filters.al",
        "agentlang 0.1;\nmodule filters;\nfn greater(x: U64) -> Bool !pure { return true; }\n",
    );
    let error = load_project(directory.path()).unwrap_err();
    let diagnostic = error
        .diagnostic()
        .expect("structured unresolved diagnostic");
    assert_eq!(diagnostic.reason_code, "AL2001");
    assert_eq!(diagnostic.symbol_path.as_deref(), Some("filters::high"));
}

#[test]
fn cross_module_function_cycle_is_not_a_module_reference_cycle() {
    let directory = project_fixture();
    let a_source = "agentlang 0.1;\nmodule a;\nfn first() -> Unit !pure { @next: Unit = b::second(); return @next; }\n";
    let b_source = "agentlang 0.1;\nmodule b;\nfn second() -> Unit !pure { @next: Unit = a::first(); return @next; }\n";
    write_module(directory.path(), "a.al", a_source);
    write_module(directory.path(), "b.al", b_source);
    let error = load_project(directory.path()).unwrap_err();
    let diagnostic = error.diagnostic().expect("structured recursion diagnostic");
    assert_eq!(diagnostic.reason_code, "AL3003");
    assert_eq!(diagnostic.symbol_path.as_deref(), Some("a::first"));
    assert_eq!(diagnostic.node_id.as_deref(), Some("next"));
    assert_eq!(
        &a_source[diagnostic.primary.span.byte_start..diagnostic.primary.span.byte_end],
        "@next: Unit = b::second();"
    );
    assert_eq!(diagnostic.related.len(), 1);
    assert!(diagnostic.related[0].path.ends_with("b.al"));
    assert_eq!(diagnostic.related[0].span.line_start, 3);
}

#[test]
fn removing_journal_ordering_rejects_conflicting_effects() {
    let directory = project_fixture();
    let source = include_str!("../../../docs/v0.1/examples/order.al");
    let mutated = source.replace(" after @before", "");
    assert_ne!(source, mutated);
    write_module(directory.path(), "order.al", &mutated);
    let error = load_project(directory.path()).unwrap_err();
    let diagnostic = error
        .diagnostic()
        .expect("structured effect-conflict diagnostic");
    assert_eq!(diagnostic.reason_code, "AL3005");
    assert_eq!(diagnostic.symbol_path.as_deref(), Some("order::snapshot"));
    assert_eq!(diagnostic.node_id.as_deref(), Some("marked"));
    assert_eq!(diagnostic.primary.span.line_start, 9);
    assert_eq!(diagnostic.related.len(), 1);
    assert_eq!(diagnostic.related[0].span.line_start, 8);
}

#[test]
fn omitted_transitive_write_effect_is_rejected() {
    let directory = project_fixture();
    let source = include_str!("../../../docs/v0.1/examples/alerts.al");
    let mutated = source.replace(
        "fn run() -> Result<Unit, Fault> !{read(samples), write(summary)}",
        "fn run() -> Result<Unit, Fault> !{read(samples)}",
    );
    assert_ne!(source, mutated);
    write_module(directory.path(), "alerts.al", &mutated);
    let error = load_project(directory.path()).unwrap_err();
    let diagnostic = error.diagnostic().expect("structured effect diagnostic");
    assert_eq!(diagnostic.reason_code, "AL3006");
    assert_eq!(diagnostic.symbol_path.as_deref(), Some("alerts::run"));
    assert_eq!(diagnostic.node_id.as_deref(), Some("report"));
    assert_eq!(diagnostic.primary.span.line_start, 37);
    assert_eq!(diagnostic.related.len(), 1);
    assert_eq!(diagnostic.related[0].span.line_start, 24);
}

#[test]
fn recursive_record_type_reports_the_cross_module_path() {
    let directory = project_fixture();
    let a_source = "agentlang 0.1;\nmodule a;\nrecord A { value: List<b::B> }\nfn run() -> Unit !pure { return unit; }\n";
    let b_source = "agentlang 0.1;\nmodule b;\nrecord B { value: Result<a::A, Unit> }\nfn run() -> Unit !pure { return unit; }\n";
    write_module(directory.path(), "a.al", a_source);
    write_module(directory.path(), "b.al", b_source);
    let error = load_project(directory.path()).unwrap_err();
    let diagnostic = error
        .diagnostic()
        .expect("structured type-cycle diagnostic");
    assert_eq!(diagnostic.reason_code, "AL3004");
    assert_eq!(diagnostic.symbol_path.as_deref(), Some("a::A"));
    assert_eq!(
        &a_source[diagnostic.primary.span.byte_start..diagnostic.primary.span.byte_end],
        "record A { value: List<b::B> }"
    );
    assert_eq!(diagnostic.related.len(), 1);
    assert!(diagnostic.related[0].path.ends_with("b.al"));
    assert_eq!(diagnostic.related[0].span.line_start, 3);
}
