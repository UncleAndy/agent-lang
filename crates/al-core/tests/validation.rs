use al_core::{Error, load_project};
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
    write_module(
        directory.path(),
        "a.al",
        "agentlang 0.1;\nmodule a;\nfn first() -> Unit !pure { @next: Unit = b::second(); return @next; }\n",
    );
    write_module(
        directory.path(),
        "b.al",
        "agentlang 0.1;\nmodule b;\nfn second() -> Unit !pure { @next: Unit = a::first(); return @next; }\n",
    );
    let error = load_project(directory.path()).unwrap_err().to_string();
    assert!(error.contains("recursive call cycle"), "{error}");
    assert!(error.contains("a::first"), "{error}");
    assert!(error.contains("b::second"), "{error}");
}

#[test]
fn removing_journal_ordering_rejects_conflicting_effects() {
    let directory = project_fixture();
    let source = include_str!("../../../docs/v0.1/examples/order.al");
    let mutated = source.replace(" after @before", "");
    assert_ne!(source, mutated);
    write_module(directory.path(), "order.al", &mutated);
    let error = load_project(directory.path()).unwrap_err().to_string();
    assert!(error.contains("unordered conflicting effects"), "{error}");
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
    let error = load_project(directory.path()).unwrap_err().to_string();
    assert!(
        error.contains("undeclared effect write(alerts::summary)"),
        "{error}"
    );
}

#[test]
fn recursive_record_type_reports_the_cross_module_path() {
    let directory = project_fixture();
    write_module(
        directory.path(),
        "a.al",
        "agentlang 0.1;\nmodule a;\nrecord A { value: List<b::B> }\nfn run() -> Unit !pure { return unit; }\n",
    );
    write_module(
        directory.path(),
        "b.al",
        "agentlang 0.1;\nmodule b;\nrecord B { value: Result<a::A, Unit> }\nfn run() -> Unit !pure { return unit; }\n",
    );
    let error = load_project(directory.path()).unwrap_err();
    assert!(matches!(error, Error::Semantic(_)), "{error}");
    let message = error.to_string();
    assert!(message.contains("recursive type cycle"), "{message}");
    assert!(message.contains("a::A"), "{message}");
    assert!(message.contains("b::B"), "{message}");
}
