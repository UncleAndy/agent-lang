use al_core::{
    DeclarationAddress, ExecutionDomain, FunctionAddress, NodeAddress, SnapshotEdgeKind,
    TransferKind, callers, impact, load_project, project_snapshot,
};
use std::fs;
use std::path::Path;

fn fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("src")).unwrap();
    dir
}

fn write_manifest(dir: &Path, sources: &str, entry: Option<&str>) {
    let entry = entry
        .map(|e| format!("\nentry = \"{e}\""))
        .unwrap_or_default();
    fs::write(
        dir.join("AgentLang.toml"),
        format!("[project]\nlanguage = \"0.1\"\nsources = [{sources}]{entry}\n"),
    )
    .unwrap();
}

fn source(dir: &Path, file: &str, name: &str) {
    fs::write(
        dir.join(file),
        format!(
            "agentlang 0.1;\nmodule {name};\n\nfn f() -> Unit !pure {{\n    return unit;\n}}\n"
        ),
    )
    .unwrap();
}

#[test]
fn loads_multiple_modules() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    source(dir.path(), "src/a.al", "lib::a");
    source(dir.path(), "src/b.al", "b");
    let project = load_project(dir.path()).unwrap();
    assert_eq!(project.modules.len(), 2);
    assert_eq!(project.entry, None);
    assert!(
        project.modules["lib::a"]
            .path
            .ends_with(Path::new("src/a.al"))
    );
}

#[test]
fn manifest_resolution_and_entry_are_checked() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", Some("a::f"));
    source(dir.path(), "src/a.al", "a");
    assert_eq!(
        load_project(dir.path()).unwrap().entry,
        Some("a::f".to_owned())
    );
    let missing = fixture();
    write_manifest(missing.path(), "\"src\"", Some("a::missing"));
    source(missing.path(), "src/a.al", "a");
    assert!(
        load_project(missing.path())
            .unwrap_err()
            .to_string()
            .contains("entry function")
    );
}

#[test]
fn duplicate_and_unsafe_source_are_rejected() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    source(dir.path(), "src/a.al", "a");
    source(dir.path(), "src/b.al", "a");
    assert!(
        load_project(dir.path())
            .unwrap_err()
            .to_string()
            .contains("duplicate module")
    );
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
    fs::write(
        outside.path().join("out.al"),
        "agentlang 0.1;\nmodule outside;\n",
    )
    .unwrap();
    std::os::unix::fs::symlink(outside.path().join("out.al"), dir.path().join("src/out.al"))
        .unwrap();
    assert!(
        load_project(dir.path())
            .unwrap_err()
            .to_string()
            .contains("symlink")
    );
}

#[test]
fn version_02_domain_annotations_are_retained_in_execution_regions() {
    let dir = fixture();
    fs::write(
        dir.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.2\"\nsources = [\"src\"]\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.2;\nmodule a;\nfn local() -> Unit !pure domain compute { return unit; }\nfn query() -> Unit !pure domain relational { return unit; }\n",
    )
    .unwrap();

    let project = load_project(dir.path()).unwrap();
    assert_eq!(project.language, "0.2");
    let snapshot = project_snapshot(&project).unwrap();
    let domain = |function: &str| {
        snapshot
            .execution
            .regions
            .values()
            .find(|region| region.address.function.function == function)
            .unwrap()
            .domain
    };
    assert_eq!(domain("local"), ExecutionDomain::Compute);
    assert_eq!(domain("query"), ExecutionDomain::Relational);
}

#[test]
fn version_02_relational_caller_specializes_pure_boolean_field_predicate() {
    let dir = fixture();
    fs::write(
        dir.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.2\"\nsources = [\"src\"]\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/model.al"),
        "agentlang 0.2;\nmodule model;\nrecord Entry { published: Bool }\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/rules.al"),
        "agentlang 0.2;\nmodule rules;\nfn is_published(entry: model::Entry) -> Bool !pure { return entry.published; }\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/query.al"),
        "agentlang 0.2;\nmodule query;\nfn predicate(entry: model::Entry) -> Bool !pure domain relational { @visible: Bool = rules::is_published(entry); return @visible; }\nfn local(entry: model::Entry) -> Bool !pure { @visible: Bool = rules::is_published(entry); return @visible; }\n",
    )
    .unwrap();

    let project = load_project(dir.path()).unwrap();
    let snapshot = project_snapshot(&project).unwrap();
    let predicate = snapshot
        .execution
        .regions
        .values()
        .find(|region| region.address.function.function == "is_published")
        .unwrap();
    assert_eq!(predicate.domain, ExecutionDomain::Compute);
    assert_eq!(
        predicate.domain_constraints,
        [ExecutionDomain::Compute, ExecutionDomain::Relational].into()
    );
    assert!(snapshot.execution.call_sites.iter().any(|call| {
        call.call_site.function.function == "predicate"
            && call.callee == "rules::is_published"
            && call.domain == ExecutionDomain::Relational
            && call
                .target_region
                .as_ref()
                .is_some_and(|region| region.function.function == "is_published")
    }));
    assert!(snapshot.execution.call_sites.iter().any(|call| {
        call.call_site.function.function == "local"
            && call.callee == "rules::is_published"
            && call.domain == ExecutionDomain::Compute
    }));
}

#[test]
fn version_02_relational_caller_specializes_nested_boolean_field_path() {
    let dir = fixture();
    fs::write(
        dir.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.2\"\nsources = [\"src\"]\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/model.al"),
        "agentlang 0.2;\nmodule model;\nrecord Profile { published: Bool }\nrecord Entry { profile: Profile }\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/rules.al"),
        "agentlang 0.2;\nmodule rules;\nfn is_published(entry: model::Entry) -> Bool !pure { return entry.profile.published; }\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/query.al"),
        "agentlang 0.2;\nmodule query;\nfn predicate(entry: model::Entry) -> Bool !pure domain relational { @visible: Bool = rules::is_published(entry); return @visible; }\n",
    )
    .unwrap();

    let project = load_project(dir.path()).unwrap();
    let snapshot = project_snapshot(&project).unwrap();
    let predicate = snapshot
        .execution
        .regions
        .values()
        .find(|region| region.address.function.function == "is_published")
        .unwrap();
    assert_eq!(
        predicate.domain_constraints,
        [ExecutionDomain::Compute, ExecutionDomain::Relational].into()
    );
}

#[test]
fn version_02_explicit_compute_helper_is_not_specialized_for_relational_caller() {
    let dir = fixture();
    fs::write(
        dir.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.2\"\nsources = [\"src\"]\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/model.al"),
        "agentlang 0.2;\nmodule model;\nrecord Entry { published: Bool }\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/rules.al"),
        "agentlang 0.2;\nmodule rules;\nfn is_published(entry: model::Entry) -> Bool !pure domain compute { return entry.published; }\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/query.al"),
        "agentlang 0.2;\nmodule query;\nfn predicate(entry: model::Entry) -> Bool !pure domain relational { @visible: Bool = rules::is_published(entry); return @visible; }\n",
    )
    .unwrap();

    let error = load_project(dir.path()).unwrap_err();
    assert!(
        error.to_string().contains("AL4003"),
        "unexpected error: {error}"
    );
}

#[test]
fn version_02_contract_bearing_helper_is_not_relationally_specialized() {
    let dir = fixture();
    fs::write(
        dir.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.2\"\nsources = [\"src\"]\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/model.al"),
        "agentlang 0.2;\nmodule model;\nrecord Entry { published: Bool }\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/rules.al"),
        "agentlang 0.2;\nmodule rules;\nfn is_published(entry: model::Entry) -> Bool !pure requires entry.published; { return entry.published; }\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/query.al"),
        "agentlang 0.2;\nmodule query;\nfn predicate(entry: model::Entry) -> Bool !pure domain relational { @visible: Bool = rules::is_published(entry); return @visible; }\n",
    )
    .unwrap();

    let error = load_project(dir.path()).unwrap_err();
    assert!(
        error.to_string().contains("AL4003"),
        "unexpected error: {error}"
    );
}

#[test]
fn version_02_unannotated_functions_default_to_compute() {
    let dir = fixture();
    fs::write(
        dir.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.2\"\nsources = [\"src\"]\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.2;\nmodule a;\nfn local() -> Unit !pure { return unit; }\n",
    )
    .unwrap();

    let project = load_project(dir.path()).unwrap();
    let snapshot = project_snapshot(&project).unwrap();
    assert_eq!(
        snapshot.execution.regions.values().next().unwrap().domain,
        ExecutionDomain::Compute
    );
}

#[test]
fn version_02_relational_operators_infer_a_relational_region() {
    let dir = fixture();
    fs::write(
        dir.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.2\"\nsources = [\"src\"]\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.2;\nmodule rel;\nexternal scan() -> Unit !pure stable once;\nfn query() -> Unit !pure { @rows: Unit = rel::scan(); return @rows; }\n",
    )
    .unwrap();

    let project = load_project(dir.path()).unwrap();
    let snapshot = project_snapshot(&project).unwrap();
    let region = snapshot
        .execution
        .regions
        .values()
        .find(|region| region.address.function.function == "query")
        .unwrap();
    assert_eq!(region.domain, ExecutionDomain::Relational);
    assert_eq!(
        region.domain_constraints,
        [ExecutionDomain::Relational].into()
    );
    assert!(snapshot.execution.call_sites.iter().any(|call| {
        call.call_site.function.function == "query"
            && call.callee == "rel::scan"
            && call.domain == ExecutionDomain::Relational
    }));
}

#[test]
fn version_02_explicit_compute_rejects_relational_operators() {
    let dir = fixture();
    fs::write(
        dir.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.2\"\nsources = [\"src\"]\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.2;\nmodule rel;\nexternal scan() -> Unit !pure stable once;\nfn query() -> Unit !pure domain compute { @rows: Unit = rel::scan(); return @rows; }\n",
    )
    .unwrap();

    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("AL4001"), "unexpected diagnostic: {error}");
}

#[test]
fn explicit_relational_materialization_creates_a_transfer_point() {
    let dir = fixture();
    fs::write(
        dir.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.2\"\nsources = [\"src\"]\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.2;\nmodule rel;\nexternal collect() -> Result<List<U64>, Unit> !{read(rows)} stable once;\nfn query() -> Result<List<U64>, Unit> !{read(rows)} domain relational { @rows: Result<List<U64>, Unit> = rel::collect(); return @rows; }\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/b.al"),
        "agentlang 0.2;\nmodule app;\nfn run() -> Result<List<U64>, Unit> !{read(rel::rows)} { @rows: Result<List<U64>, Unit> = rel::query(); return @rows; }\n",
    )
    .unwrap();

    let project = load_project(dir.path()).unwrap();
    let snapshot = project_snapshot(&project).unwrap();
    assert_eq!(snapshot.execution.transfer_points.len(), 1);
    let transfer = &snapshot.execution.transfer_points[0];
    assert_eq!(transfer.source.function.function, "query");
    assert_eq!(transfer.source.node_id, "rows");
    assert_eq!(transfer.from.function.function, "query");
    assert_eq!(transfer.to.function.function, "run");
    assert!(transfer.value_type.contains("List<U64>"));
    assert_eq!(transfer.kind, TransferKind::MaterializedRows);
}

#[test]
fn relational_materialization_can_be_forwarded_through_a_helper() {
    let dir = fixture();
    fs::write(
        dir.path().join("AgentLang.toml"),
        r#"[project]
language = "0.2"
sources = ["src"]
"#,
    )
    .unwrap();
    fs::write(
        dir.path().join("src/rel.al"),
        r#"agentlang 0.2;
module rel;
external collect() -> Result<List<U64>, Unit> !{read(rows)} stable once;
"#,
    )
    .unwrap();
    fs::write(
        dir.path().join("src/helpers.al"),
        r#"agentlang 0.2;
module helpers;
fn materialize() -> Result<List<U64>, Unit> !{read(rel::rows)} domain relational { return rel::collect(); }
fn forward() -> Result<List<U64>, Unit> !{read(rel::rows)} domain relational { @rows: Result<List<U64>, Unit> = materialize(); return @rows; }
fn query() -> Result<Result<List<U64>, Unit>, Unit> !{read(rel::rows)} domain relational { return core::ok(forward()); }
"#,
    )
    .unwrap();
    fs::write(
        dir.path().join("src/app.al"),
        r#"agentlang 0.2;
module app;
fn run() -> Result<Result<List<U64>, Unit>, Unit> !{read(rel::rows)} { @rows: Result<Result<List<U64>, Unit>, Unit> = helpers::query(); return @rows; }
"#,
    )
    .unwrap();

    let project = load_project(dir.path()).unwrap();
    let snapshot = project_snapshot(&project).unwrap();
    assert_eq!(snapshot.execution.transfer_points.len(), 1);
    assert_eq!(
        snapshot.execution.transfer_points[0].from.function.function,
        "materialize"
    );
    assert_eq!(
        snapshot.execution.transfer_points[0]
            .from
            .function
            .module_path,
        "helpers"
    );
    assert_eq!(
        snapshot.execution.transfer_points[0]
            .source
            .function
            .function,
        "materialize"
    );
    assert!(
        snapshot
            .nodes
            .contains_key(&snapshot.execution.transfer_points[0].source)
    );
    assert!(
        snapshot.execution.transfer_points[0]
            .value_type
            .contains("List<U64>")
    );
}

#[test]
fn compute_call_rejects_unbridged_relational_scalar_result() {
    let dir = fixture();
    fs::write(
        dir.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.2\"\nsources = [\"src\"]\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/rel.al"),
        "agentlang 0.2;\nmodule rel;\nexternal scan() -> U64 !pure stable once;\nfn query() -> U64 !pure domain relational { @value: U64 = rel::scan(); return @value; }\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/app.al"),
        "agentlang 0.2;\nmodule app;\nfn run() -> U64 !pure { @value: U64 = rel::query(); return @value; }\n",
    )
    .unwrap();
    let error = load_project(dir.path()).unwrap_err();
    let diagnostic = error.diagnostic().expect("structured domain diagnostic");
    assert_eq!(diagnostic.reason_code, "AL4002");
    assert_eq!(diagnostic.node_id.as_deref(), Some("value"));
    assert!(
        diagnostic.message.contains("scalar result"),
        "{diagnostic:?}"
    );
}

#[test]
fn compute_call_accepts_explicit_u64_scalar_result_transfer() {
    let dir = fixture();
    fs::write(
        dir.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.2\"\nsources = [\"src\"]\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/rel.al"),
        r#"agentlang 0.2;
module rel;
external insert() -> Result<U64, Unit> !{write(rows)} stable once;
fn query() -> Result<U64, Unit> !{write(rows)} domain relational {
    @count: Result<U64, Unit> = rel::insert();
    return @count;
}
"#,
    )
    .unwrap();
    fs::write(
        dir.path().join("src/app.al"),
        r#"agentlang 0.2;
module app;
fn run() -> Result<U64, Unit> !{write(rel::rows)} {
    @before: U64 = core::add(1u64, 1u64);
    @count: Result<U64, Unit> = rel::query() transfer scalar after @before;
    return @count;
}
"#,
    )
    .unwrap();

    let project = load_project(dir.path()).unwrap();
    let snapshot = project_snapshot(&project).unwrap();
    assert_eq!(snapshot.execution.transfer_points.len(), 1);
    let transfer = &snapshot.execution.transfer_points[0];
    assert_eq!(transfer.source.function.function, "run");
    assert_eq!(transfer.source.node_id, "count");
    assert_eq!(transfer.from.function.function, "query");
    assert_eq!(transfer.to.function.function, "run");
    assert_eq!(transfer.value_type, "Result<U64, Unit>");
    assert_eq!(transfer.kind, TransferKind::ScalarResult);
}

#[test]
fn scalar_result_transfer_rejects_non_u64_payload() {
    let dir = fixture();
    fs::write(
        dir.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.2\"\nsources = [\"src\"]\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/rel.al"),
        r#"agentlang 0.2;
module rel;
external aggregate() -> Result<Bool, Unit> !pure stable once;
fn query() -> Result<Bool, Unit> !pure domain relational {
    @value: Result<Bool, Unit> = rel::aggregate();
    return @value;
}
"#,
    )
    .unwrap();
    fs::write(
        dir.path().join("src/app.al"),
        r#"agentlang 0.2;
module app;
fn run() -> Result<Bool, Unit> !pure {
    @value: Result<Bool, Unit> = rel::query() transfer scalar;
    return @value;
}
"#,
    )
    .unwrap();

    let error = load_project(dir.path()).unwrap_err();
    let diagnostic = error
        .diagnostic()
        .expect("structured scalar-transfer diagnostic");
    assert_eq!(diagnostic.reason_code, "AL4002");
    assert_eq!(diagnostic.node_id.as_deref(), Some("value"));
    assert_eq!(diagnostic.related.len(), 1);
    assert!(diagnostic.message.contains("U64"), "{diagnostic:?}");
}

#[test]
fn scalar_result_transfer_rejects_optional_and_list_payloads() {
    for payload in ["Option<U64>", "List<U64>"] {
        let dir = fixture();
        fs::write(
            dir.path().join("AgentLang.toml"),
            r#"[project]
language = "0.2"
sources = ["src"]
"#,
        )
        .unwrap();
        fs::write(
            dir.path().join("src/rel.al"),
            format!(
                r#"agentlang 0.2;
module rel;
opaque Option;
external fetch() -> Result<{payload}, Unit> !pure stable once;
fn query() -> Result<{payload}, Unit> !pure domain relational {{
    @value: Result<{payload}, Unit> = rel::fetch();
    return @value;
}}
"#
            ),
        )
        .unwrap();
        fs::write(
            dir.path().join("src/app.al"),
            format!(
                r#"agentlang 0.2;
module app;
opaque Option;
fn run() -> Result<{payload}, Unit> !pure {{
    @value: Result<{payload}, Unit> = rel::query() transfer scalar;
    return @value;
}}
"#
            ),
        )
        .unwrap();

        let error = load_project(dir.path()).unwrap_err().to_string();
        assert!(
            error.contains("AL4002"),
            "{payload} should not be scalar-transferable: {error}"
        );
    }
}

#[test]
fn scalar_result_transfer_rejects_v01_source() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        r#"agentlang 0.1;
module a;
external scalar() -> Result<U64, Unit> !pure stable once;
fn run() -> Result<U64, Unit> !pure {
    @value: Result<U64, Unit> = scalar() transfer scalar;
    return @value;
}
"#,
    )
    .unwrap();

    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(
        error.contains("0.2"),
        "v0.1 must reject transfer scalar as a v0.2 feature: {error}"
    );
}

#[test]
fn scalar_result_transfer_rejects_relational_caller() {
    let dir = fixture();
    fs::write(
        dir.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.2\"\nsources = [\"src\"]\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/rel.al"),
        r#"agentlang 0.2;
module rel;
external insert() -> Result<U64, Unit> !{write(rows)} stable once;
fn query() -> Result<U64, Unit> !{write(rows)} domain relational {
    @value: Result<U64, Unit> = rel::insert() transfer scalar;
    return @value;
}
"#,
    )
    .unwrap();

    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("AL4002"), "unexpected diagnostic: {error}");
}

#[test]
fn scalar_result_transfer_rejects_same_domain_call() {
    let dir = fixture();
    fs::write(
        dir.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.2\"\nsources = [\"src\"]\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/app.al"),
        r#"agentlang 0.2;
module app;
external scalar() -> Result<U64, Unit> !pure stable once;
fn run() -> Result<U64, Unit> !pure {
    @value: Result<U64, Unit> = scalar() transfer scalar;
    return @value;
}
"#,
    )
    .unwrap();

    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("AL4002"), "unexpected diagnostic: {error}");
}

#[test]
fn relational_plan_cannot_cross_into_compute_without_materialization() {
    let dir = fixture();
    fs::write(
        dir.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.2\"\nsources = [\"src\"]\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.2;\nmodule rel;\nopaque Relation;\nexternal scan() -> Relation<U64> !pure stable once;\nfn query() -> Relation<U64> !pure domain relational { @plan: Relation<U64> = rel::scan(); return @plan; }\nfn run() -> Relation<U64> !pure { @plan: Relation<U64> = rel::query(); return @plan; }\n",
    )
    .unwrap();

    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("AL4002"), "unexpected diagnostic: {error}");
}

#[test]
fn relational_region_rejects_compute_callback_without_a_bridge() {
    let dir = fixture();
    fs::write(
        dir.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.2\"\nsources = [\"src\"]\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.2;\nmodule a;\nfn local(value: U64) -> U64 !pure { return value; }\nfn query(values: List<U64>) -> List<U64> !pure domain relational { @mapped: List<U64> = core::map(values, &local); return @mapped; }\n",
    )
    .unwrap();
    let error = load_project(dir.path()).unwrap_err();
    let diagnostic = error.diagnostic().expect("structured domain diagnostic");
    assert_eq!(diagnostic.reason_code, "AL4003");
    assert_eq!(diagnostic.node_id.as_deref(), Some("mapped"));
    assert!(diagnostic.message.contains("a::local"), "{diagnostic:?}");
}

#[test]
fn relational_region_rejects_external_callback_without_a_bridge() {
    let dir = fixture();
    fs::write(
        dir.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.2\"\nsources = [\"src\"]\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.2;\nmodule a;\nexternal transform(value: U64) -> U64 !pure stable once;\nfn query(values: List<U64>) -> List<U64> !pure domain relational { @mapped: List<U64> = core::map(values, &transform); return @mapped; }\n",
    )
    .unwrap();
    let error = load_project(dir.path()).unwrap_err();
    let diagnostic = error.diagnostic().expect("structured domain diagnostic");
    assert_eq!(diagnostic.reason_code, "AL4003");
    assert_eq!(diagnostic.node_id.as_deref(), Some("mapped"));
    assert!(
        diagnostic.message.contains("a::transform"),
        "{diagnostic:?}"
    );
}

#[test]
fn version_01_rejects_execution_domain_annotations() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn local() -> Unit !pure domain compute { return unit; }\n",
    )
    .unwrap();

    assert!(
        load_project(dir.path())
            .unwrap_err()
            .to_string()
            .contains("0.1")
    );
}

#[test]
fn version_01_rel_namespace_does_not_change_compute_placement() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule rel;\nexternal filter() -> Unit !pure stable once;\nfn local() -> Unit !pure { @value: Unit = rel::filter(); return @value; }\n",
    )
    .unwrap();

    let project = load_project(dir.path()).unwrap();
    let snapshot = project_snapshot(&project).unwrap();
    assert!(snapshot.execution.regions.values().all(|region| {
        region.domain == ExecutionDomain::Compute
            && region.domain_constraints == [ExecutionDomain::Compute].into()
    }));
}

#[test]
fn project_manifest_and_module_versions_must_match() {
    let dir = fixture();
    fs::write(
        dir.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.2\"\nsources = [\"src\"]\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn local() -> Unit !pure { return unit; }\n",
    )
    .unwrap();

    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(
        error.contains("manifest selects 0.2"),
        "unexpected error: {error}"
    );
}

#[test]
fn rejects_unsupported_language_and_bad_sources() {
    let dir = fixture();
    fs::write(
        dir.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.3\"\nsources = [\"src\"]\n",
    )
    .unwrap();
    assert!(
        load_project(dir.path())
            .unwrap_err()
            .to_string()
            .contains("unsupported")
    );
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/bad.al"),
        "agentlang 0.1;\nmodule bad;\nfn unfinished() -> Unit !pure {\n",
    )
    .unwrap();
    assert!(
        load_project(dir.path())
            .unwrap_err()
            .to_string()
            .contains("syntax")
    );
}

#[test]
fn loads_published_examples_structurally() {
    for file in ["alerts", "euclid", "order", "peak"] {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/v0.1/examples");
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("src")).unwrap();
        fs::copy(
            root.join(format!("{file}.al")),
            dir.path().join("src/example.al"),
        )
        .unwrap();
        write_manifest(dir.path(), "\"src\"", None);
        let project = load_project(dir.path()).unwrap();
        assert_eq!(project.modules.len(), 1);
    }
}

#[test]
fn single_file_mode_loads_one_module() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/v0.1/examples/order.al");
    let project = load_project(&path).unwrap();
    assert_eq!(project.modules.len(), 1);
    assert!(project.modules.contains_key("order"));
    assert_eq!(project.entry, None);
}

#[test]
fn duplicate_source_roots_are_rejected() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\", \"src\"", None);
    source(dir.path(), "src/a.al", "a");
    assert!(
        load_project(dir.path())
            .unwrap_err()
            .to_string()
            .contains("duplicate source")
    );
}

#[test]
fn overlapping_source_roots_are_rejected() {
    let dir = fixture();
    fs::create_dir(dir.path().join("src/nested")).unwrap();
    write_manifest(dir.path(), "\"src\", \"src/nested\"", None);
    source(dir.path(), "src/nested/a.al", "a");
    assert!(
        load_project(dir.path())
            .unwrap_err()
            .to_string()
            .contains("duplicate source file")
    );
}

#[test]
fn signatures_keep_parameters_return_type_and_effects() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn f(x: U64, ys: List<U64>) -> Nat !pure { return 1n; }\n",
    )
    .unwrap();
    let project = load_project(dir.path()).unwrap();
    let signature = &project.modules["a"].functions[0];
    assert_eq!(signature.args, ["x", "ys"]);
    assert_eq!(signature.arg_types, ["U64", "List<U64>"]);
    assert_eq!(signature.returns, "Nat");
    assert!(signature.pure);
}

#[test]
fn qualified_references_and_same_named_functions_parse_across_modules() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/filters.al"),
        "agentlang 0.1;\nmodule filters;\nrecord Row { value: U64 }\nfn high(x: U64) -> Bool !pure { return true; }\n",
    )
    .unwrap();
    fs::write(dir.path().join("src/alerts.al"), "agentlang 0.1;\nmodule alerts;\nrecord Row { value: U64 }\nfn high(x: U64) -> Bool !pure { return false; }\nfn select(xs: List<U64>) -> List<U64> !pure { @kept: List<U64> = core::filter(xs, &filters::high); return @kept; }\nfn read_row(row: filters::Row) -> U64 !pure { return row.value; }\n").unwrap();
    let project = load_project(dir.path()).unwrap();
    assert_eq!(
        project.modules["filters"]
            .functions
            .iter()
            .filter(|f| f.name == "high")
            .count(),
        1
    );
    assert_eq!(
        project.modules["alerts"]
            .functions
            .iter()
            .filter(|f| f.name == "high")
            .count(),
        1
    );
    assert_eq!(
        project.modules["alerts"]
            .functions
            .iter()
            .filter(|f| f.name == "select")
            .count(),
        1
    );
}

#[test]
fn rejects_executable_build_metadata() {
    let dir = fixture();
    fs::write(dir.path().join("AgentLang.toml"), "[project]\nlanguage = \"0.1\"\nsources = [\"src\"]\n\n[build]\ncommand = \"compile application.rs\"\n").unwrap();
    source(dir.path(), "src/a.al", "a");
    assert!(
        load_project(dir.path())
            .unwrap_err()
            .to_string()
            .contains("unsupported manifest key")
    );
}

#[test]
fn rejects_native_application_source_in_source_root() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    source(dir.path(), "src/a.al", "a");
    fs::write(dir.path().join("src/handler.rs"), "pub fn handle() {}\n").unwrap();
    assert!(
        load_project(dir.path())
            .unwrap_err()
            .to_string()
            .contains("native application source")
    );
}

#[test]
fn allows_declared_stylesheets_and_infrastructure_outside_source_roots() {
    let dir = fixture();
    source(dir.path(), "src/a.al", "a");
    fs::write(dir.path().join("src/site.css"), "body { color: black; }\n").unwrap();
    fs::write(dir.path().join("flake.nix"), "{ }\n").unwrap();
    fs::write(dir.path().join("deploy.sh"), "#!/bin/sh\ntrue\n").unwrap();
    fs::write(
        dir.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.1\"\nsources = [\"src\"]\nresources = [\"src/site.css\"]\n",
    )
    .unwrap();
    let project = load_project(dir.path()).unwrap();
    assert_eq!(project.modules.len(), 1);
    assert_eq!(project.resources.len(), 1);
    assert!(project.resources[0].ends_with("site.css"));
}

#[test]
fn rejects_application_sql_resource() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    source(dir.path(), "src/a.al", "a");
    fs::write(dir.path().join("src/query.sql"), "SELECT 1;\n").unwrap();
    assert!(
        load_project(dir.path())
            .unwrap_err()
            .to_string()
            .contains("undeclared non-AgentLang source")
    );
}

#[test]
fn missing_qualified_callback_target_is_rejected() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn select(xs: List<U64>) -> List<U64> !pure { @kept: List<U64> = core::filter(xs, &missing::high); return @kept; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("unresolved reference"), "{error}");
    assert!(error.contains("missing::high"), "{error}");
}

#[test]
fn duplicate_type_declarations_are_rejected() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nrecord Same { value: U64 }\nenum Same { One, Two }\nfn f() -> Unit !pure { return unit; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("duplicate declaration"), "{error}");
    assert!(error.contains("Same"), "{error}");
}

#[test]
fn completion_dependency_cycles_are_rejected() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    let source = "agentlang 0.1;\nmodule a;\nfn identity(x: Unit) -> Unit !pure { return x; }\nfn f() -> Unit !pure { @first: Unit = identity(unit) after @second; @second: Unit = identity(unit) after @first; return @first; }\n";
    fs::write(dir.path().join("src/a.al"), source).unwrap();
    let error = load_project(dir.path()).unwrap_err();
    let diagnostic = error
        .diagnostic()
        .expect("structured dependency-cycle diagnostic");
    assert_eq!(diagnostic.reason_code, "AL3007");
    assert_eq!(diagnostic.symbol_path.as_deref(), Some("a::f"));
    assert_eq!(diagnostic.node_id.as_deref(), Some("first"));
    assert_eq!(diagnostic.related.len(), 1);
    assert_eq!(
        &source[diagnostic.primary.span.byte_start..diagnostic.primary.span.byte_end],
        "@first: Unit = identity(unit) after @second;"
    );
    assert_eq!(
        &source[diagnostic.related[0].span.byte_start..diagnostic.related[0].span.byte_end],
        "@second: Unit = identity(unit) after @first;"
    );
}

#[test]
fn missing_completion_dependency_is_rejected() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn identity(x: Unit) -> Unit !pure { return x; }\nfn f() -> Unit !pure { @first: Unit = identity(unit) after @missing; return @first; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("unknown completion dependency"), "{error}");
}

#[test]
fn unknown_value_reference_is_rejected() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn f() -> Unit !pure { return @absent; }\n",
    )
    .unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("unknown value reference"), "{error}");
    assert!(error.contains("@absent"), "{error}");
}

#[test]
fn filter_rejects_callback_with_wrong_input_type() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn bad(x: Text) -> Bool !pure { return true; }\nfn select(xs: List<U64>) -> List<U64> !pure { @kept: List<U64> = core::filter(xs, &bad); return @kept; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("callback signature mismatch"), "{error}");
    assert!(error.contains("bad"), "{error}");
}

#[test]
fn filter_rejects_extra_arguments() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn good(x: U64) -> Bool !pure { return true; }\nfn select(xs: List<U64>) -> List<U64> !pure { @kept: List<U64> = core::filter(xs, &good, xs); return @kept; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(
        error.contains("core::filter expects one list and one callback"),
        "{error}"
    );
}

#[test]
fn map_rejects_callback_with_wrong_input_type() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn convert(x: Text) -> U64 !pure { return 1u64; }\nfn map_values(xs: List<U64>) -> List<U64> !pure { @mapped: List<U64> = core::map(xs, &convert); return @mapped; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("callback signature mismatch"), "{error}");
    assert!(error.contains("convert"), "{error}");
}

#[test]
fn map_accepts_callback_and_output_types_that_match() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn render(x: U64) -> Text !pure { return \"value\"; }\nfn map_values(xs: List<U64>) -> List<Text> !pure { @mapped: List<Text> = core::map(xs, &render); return @mapped; }\n").unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn len_rejects_non_list_input() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn count(value: U64) -> Nat !pure { @length: Nat = core::len(value); return @length; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("type mismatch for core::len"), "{error}");
}

#[test]
fn len_accepts_list_input_and_nat_result() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn count(values: List<Text>) -> Nat !pure { @length: Nat = core::len(values); return @length; }\n").unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn len_rejects_extra_literal_argument() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn count(values: List<Text>) -> Nat !pure { @length: Nat = core::len(values, 1u64); return @length; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("type mismatch for core::len"), "{error}");
}

#[test]
fn not_rejects_non_boolean_input() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn invert(value: U64) -> Bool !pure { @inverted: Bool = core::not(value); return @inverted; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("type mismatch for core::not"), "{error}");
}

#[test]
fn not_accepts_boolean_literal_and_bool_result() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn invert() -> Bool !pure { @inverted: Bool = core::not(true); return @inverted; }\n").unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn direct_call_rejects_wrong_input_type() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn accept(x: Text) -> Text !pure { return x; }\nfn run() -> Text !pure { @call: Text = accept(1u64); return @call; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("type mismatch for call"), "{error}");
}

#[test]
fn direct_call_rejects_extra_literal_argument() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn accept(x: U64) -> U64 !pure { return x; }\nfn run() -> U64 !pure { @call: U64 = accept(1u64, 2u64); return @call; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("type mismatch for call"), "{error}");
}

#[test]
fn direct_call_rejects_wrong_result_annotation() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn accept(x: U64) -> U64 !pure { return x; }\nfn run() -> Text !pure { @call: Text = accept(1u64); return @call; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("type mismatch for call"), "{error}");
}

#[test]
fn direct_call_resolves_forward_function_in_other_module() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn run() -> Text !pure { @call: Text = b::accept(\"hello\"); return @call; }\n").unwrap();
    fs::write(
        dir.path().join("src/b.al"),
        "agentlang 0.1;\nmodule b;\nfn accept(x: Text) -> Text !pure { return x; }\n",
    )
    .unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn data_dependency_cycles_are_rejected() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    let source = "agentlang 0.1;\nmodule a;\nfn identity(x: Unit) -> Unit !pure { return x; }\nfn f() -> Unit !pure { @first: Unit = identity(@second); @second: Unit = identity(@first); return @first; }\n";
    fs::write(dir.path().join("src/a.al"), source).unwrap();
    let error = load_project(dir.path()).unwrap_err();
    let diagnostic = error
        .diagnostic()
        .expect("structured dependency-cycle diagnostic");
    assert_eq!(diagnostic.reason_code, "AL3007");
    assert_eq!(diagnostic.symbol_path.as_deref(), Some("a::f"));
    assert_eq!(diagnostic.node_id.as_deref(), Some("first"));
    assert_eq!(diagnostic.related.len(), 1);
    assert_eq!(
        &source[diagnostic.primary.span.byte_start..diagnostic.primary.span.byte_end],
        "@first: Unit = identity(@second);"
    );
    assert_eq!(
        &source[diagnostic.related[0].span.byte_start..diagnostic.related[0].span.byte_end],
        "@second: Unit = identity(@first);"
    );
}

#[test]
fn return_rejects_mismatched_parameter_type() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn wrong(x: U64) -> Text !pure { return x; }\n",
    )
    .unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("return type mismatch"), "{error}");
}

#[test]
fn call_requires_declared_external_effect() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nexternal save() -> Unit !{write(journal)} variable once;\nfn run() -> Unit !pure { @saved: Unit = save(); return @saved; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("undeclared effect"), "{error}");
}

#[test]
fn direct_return_call_requires_declared_effect() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nexternal read_flag() -> Bool !{read(settings)} stable once;\nfn run() -> Bool !pure { return read_flag(); }\n",
    )
    .unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(
        error.contains("undeclared effect read(a::settings)"),
        "{error}"
    );
}

#[test]
fn nested_return_call_requires_declared_effect() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nexternal read_flag() -> Bool !{read(settings)} stable once;\nfn run() -> Bool !pure { return core::not(read_flag()); }\n",
    )
    .unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(
        error.contains("undeclared effect read(a::settings)"),
        "{error}"
    );
}

#[test]
fn nested_node_call_requires_declared_effect() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nexternal read_flag() -> Bool !{read(settings)} stable once;\nfn run() -> Bool !pure { @negated: Bool = core::not(read_flag()); return @negated; }\n",
    )
    .unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(
        error.contains("undeclared effect read(a::settings)"),
        "{error}"
    );
}

#[test]
fn nested_node_effect_conflicts_with_an_unordered_write() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nexternal write_flag() -> Bool !{write(settings)} variable once;\nfn run() -> Bool !{write(settings)} { @negated: Bool = core::not(write_flag()); @other: Bool = write_flag(); return @other; }\n",
    )
    .unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("unordered conflicting effects"), "{error}");
}

#[test]
fn higher_order_callback_requires_transitive_effect() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nexternal save(x: U64) -> U64 !{write(journal)} variable once;\nfn publish(x: U64) -> U64 !{write(journal)} { @saved: U64 = save(x); return @saved; }\nfn run(flag: Bool, x: U64) -> U64 !pure { @picked: U64 = core::choose(flag, x, &publish, &publish); return @picked; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(
        error.contains("undeclared effect write(a::journal)"),
        "{error}"
    );
}

#[test]
fn qualified_resource_effect_matches_across_modules() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn run() -> Unit !{write(b::journal)} { @saved: Unit = b::save(); return @saved; }\n").unwrap();
    fs::write(
        dir.path().join("src/b.al"),
        "agentlang 0.1;\nmodule b;\nexternal save() -> Unit !{write(journal)} variable once;\n",
    )
    .unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn unordered_conflicting_effects_are_rejected() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    let source = include_str!("../../../docs/v0.1/examples/order.al");
    fs::write(
        dir.path().join("src/order.al"),
        source.replace(" after @before", ""),
    )
    .unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("unordered conflicting effects"), "{error}");
}

#[cfg(unix)]
#[test]
fn declared_resource_symlink_is_rejected_relative_to_manifest() {
    let dir = fixture();
    source(dir.path(), "src/a.al", "a");
    fs::create_dir(dir.path().join("assets")).unwrap();
    fs::write(dir.path().join("assets/original.css"), "body {}\n").unwrap();
    std::os::unix::fs::symlink("original.css", dir.path().join("assets/linked.css")).unwrap();
    fs::write(
        dir.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.1\"\nsources = [\"src\"]\nresources = [\"assets/linked.css\"]\n",
    )
    .unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("symlink"), "{error}");
}

#[test]
fn recursive_calls_across_modules_are_rejected() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn first() -> Unit !pure { @next: Unit = b::second(); return @next; }\n").unwrap();
    fs::write(dir.path().join("src/b.al"), "agentlang 0.1;\nmodule b;\nfn second() -> Unit !pure { @next: Unit = a::first(); return @next; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("recursive call cycle"), "{error}");
}

#[test]
fn alerts_run_requires_write_from_case_result_callback() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    let source = include_str!("../../../docs/v0.1/examples/alerts.al");
    let mutation = source.replace(
        "fn run() -> Result<Unit, Fault> !{read(samples), write(summary)}",
        "fn run() -> Result<Unit, Fault> !{read(samples)}",
    );
    assert_ne!(mutation, source);
    fs::write(dir.path().join("src/alerts.al"), mutation).unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(
        error.contains("undeclared effect write(alerts::summary)"),
        "{error}"
    );
}

#[test]
fn split_alerts_fixture_resolves_moved_callback() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&root).unwrap();
    assert_eq!(project.modules.len(), 2);
    let alerts = &project.modules["alerts"];
    let callback = &alerts
        .bodies
        .iter()
        .find(|body| body.function == "count_high")
        .unwrap()
        .nodes[0]
        .callbacks[0];
    assert_eq!(callback, "filters::high");
}

#[test]
fn callers_includes_callbacks_nested_in_return_expressions() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn count(values: List<U64>) -> Nat !pure { return core::len(core::filter(values, &b::positive)); }\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/b.al"),
        "agentlang 0.1;\nmodule b;\nfn positive(value: U64) -> Bool !pure { return true; }\n",
    )
    .unwrap();
    let project = load_project(dir.path()).unwrap();
    let sites = callers(&project, "b::positive");
    assert_eq!(sites.len(), 1);
    assert_eq!(sites[0].module, "a");
    assert_eq!(sites[0].function, "count");
    assert!(sites[0].callback);
    assert_eq!(impact(&project, "b::positive"), ["a::count", "b::positive"]);
}

#[test]
fn callers_keeps_repeated_nested_calls_distinct() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn check() -> Bool !pure { return true; }\nfn combine() -> Bool !pure { return core::and(check(), check()); }\n",
    )
    .unwrap();
    let project = load_project(dir.path()).unwrap();
    let sites = callers(&project, "a::check");
    assert_eq!(sites.len(), 2);
    assert_ne!(sites[0].node, sites[1].node);
}

#[test]
fn callers_keep_each_call_site_distinct() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&root).unwrap();
    let sites = callers(&project, "filters::high");
    assert_eq!(sites.len(), 1);
    assert_eq!(sites[0].module, "alerts");
    assert_eq!(sites[0].function, "count_high");
    assert_eq!(sites[0].node, "kept");
}

#[test]
fn impact_includes_transitive_callback_consumers() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/split-alerts");
    let project = load_project(&root).unwrap();
    assert_eq!(
        impact(&project, "filters::high"),
        [
            "alerts::count_high",
            "alerts::publish",
            "alerts::run",
            "filters::high"
        ]
    );
}

#[test]
fn unknown_core_operation_is_rejected() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn f() -> Unit !pure { @fake: Unit = core::invented(unit); return @fake; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(
        error.contains("unsupported core operation core::invented"),
        "{error}"
    );
}

#[test]
fn projection_rejects_missing_record_field() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nrecord State { count: U64 }\nfn count(s: State) -> U64 !pure { return s.missing; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("unknown field missing"), "{error}");
}

#[test]
fn nested_qualified_record_projection_uses_defining_module() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn extract(s: b::Outer) -> U64 !pure { return s.inner.count; }\n").unwrap();
    fs::write(
        dir.path().join("src/b.al"),
        "agentlang 0.1;\nmodule b;\nrecord Inner { count: U64 }\nrecord Outer { inner: Inner }\n",
    )
    .unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn cross_module_projection_retains_nominal_record_identity() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn extract(s: b::Outer) -> b::Inner !pure { return s.inner; }\n").unwrap();
    fs::write(
        dir.path().join("src/b.al"),
        "agentlang 0.1;\nmodule b;\nrecord Inner { count: U64 }\nrecord Outer { inner: Inner }\n",
    )
    .unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn record_projection_argument_checks_type() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nrecord State { count: U64 }\nfn accept(x: U64) -> U64 !pure { return x; }\nfn extract(s: State) -> U64 !pure { @v: U64 = accept(s.count); return @v; }\n").unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn record_projection_rejects_wrong_return_type() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nrecord State { count: U64 }\nfn extract(s: State) -> Text !pure { return s.count; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("return type mismatch"), "{error}");
}

#[test]
fn record_rejects_duplicate_field_names() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nrecord State { count: U64, count: Text }\n",
    )
    .unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("duplicate field count"), "{error}");
}

#[test]
fn record_projection_argument_rejects_wrong_field_type() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nrecord State { count: U64 }\nfn accept(x: Text) -> Text !pure { return x; }\nfn extract(s: State) -> Text !pure { @v: Text = accept(s.count); return @v; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("type mismatch for call accept"), "{error}");
}

#[test]
fn projection_rejects_non_record_field_access() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn extract(s: U64) -> U64 !pure { return s.count; }\n",
    )
    .unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("non-record type U64"), "{error}");
}

#[test]
fn dotted_text_literal_is_not_a_record_projection() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn accept(x: Text) -> Text !pure { return x; }\nfn extract() -> Text !pure { @v: Text = accept(\"a.b\"); return @v; }\n").unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn dotted_text_literal_return_is_not_a_projection() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn extract() -> Text !pure { return \"a.b\"; }\n",
    )
    .unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn numeric_comparison_rejects_mixed_operand_types() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn compare(a: U64, b: Nat) -> Bool !pure { @v: Bool = core::lt(a, b); return @v; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("type mismatch for core::lt"), "{error}");
}

#[test]
fn numeric_comparison_rejects_non_boolean_result() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn compare(a: U64, b: U64) -> U64 !pure { @v: U64 = core::ge(a, b); return @v; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("type mismatch for core::ge"), "{error}");
}

#[test]
fn numeric_comparison_accepts_record_field_and_literal() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nrecord State { count: U64 }\nfn compare(s: State) -> Bool !pure { @v: Bool = core::gt(s.count, 0u64); return @v; }\n").unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn arithmetic_rejects_mixed_numeric_types() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn compute(a: U64, b: Nat) -> U64 !pure { @v: U64 = core::add(a, b); return @v; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("type mismatch for core::add"), "{error}");
}

#[test]
fn arithmetic_rejects_wrong_result_type() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn compute(a: Nat, b: Nat) -> Bool !pure { @v: Bool = core::rem(a, b); return @v; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("type mismatch for core::rem"), "{error}");
}

#[test]
fn arithmetic_accepts_u64_record_projection() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nrecord State { count: U64 }\nfn compute(s: State) -> U64 !pure { @v: U64 = core::sub(s.count, 1u64); return @v; }\n").unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn checked_arithmetic_rejects_nat_operand() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn compute(a: Nat, b: U64) -> Result<U64, Unit> !pure { @v: Result<U64, Unit> = core::checked_add(a, b); return @v; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(
        error.contains("type mismatch for core::checked_add"),
        "{error}"
    );
}

#[test]
fn checked_arithmetic_rejects_plain_result() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn compute(a: U64, b: U64) -> U64 !pure { @v: U64 = core::checked_mul(a, b); return @v; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(
        error.contains("type mismatch for core::checked_mul"),
        "{error}"
    );
}

#[test]
fn checked_arithmetic_accepts_u64_inputs() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn compute(a: U64, b: U64) -> Result<U64, Unit> !pure { @v: Result<U64, Unit> = core::checked_sub(a, b); return @v; }\n").unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn fold_rejects_incompatible_step_signature() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn bad(acc: Nat, item: Nat) -> Nat !pure { return acc; }\nfn fold(xs: List<U64>) -> Nat !pure { @v: Nat = core::fold(xs, 0n, &bad); return @v; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(
        error.contains("callback signature mismatch for core::fold"),
        "{error}"
    );
}

#[test]
fn fold_rejects_wrong_output_annotation() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn step(acc: Nat, item: U64) -> Nat !pure { return acc; }\nfn fold(xs: List<U64>) -> U64 !pure { @v: U64 = core::fold(xs, 0n, &step); return @v; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(
        error.contains("callback signature mismatch for core::fold"),
        "{error}"
    );
}

#[test]
fn fold_infers_nested_seed_from_step_callback_type() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nexternal step(acc: Result<U64, Text>, item: U64) -> Result<U64, Text> !pure stable once;\nfn run(xs: List<U64>) -> Result<U64, Text> !pure { @value: Result<U64, Text> = core::fold(xs, core::ok(core::add(3u64, 4u64)), &step); return @value; }\n",
    )
    .unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn fold_rejects_nested_seed_payload_mismatch() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nexternal step(acc: Result<U64, Text>, item: U64) -> Result<U64, Text> !pure stable once;\nfn run(xs: List<U64>) -> Result<U64, Text> !pure { @value: Result<U64, Text> = core::fold(xs, core::ok(true), &step); return @value; }\n",
    )
    .unwrap();

    let error = load_project(dir.path()).unwrap_err();
    let diagnostic = error.diagnostic().expect("structured Result diagnostic");
    assert_eq!(diagnostic.reason_code, "AL3001");
    assert!(diagnostic.message.contains("type mismatch for core::ok"));
}

#[test]
fn fold_accepts_qualified_step_callback() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn fold(xs: List<U64>) -> Nat !pure { @v: Nat = core::fold(xs, 0n, &b::step); return @v; }\n").unwrap();
    fs::write(
        dir.path().join("src/b.al"),
        "agentlang 0.1;\nmodule b;\nfn step(acc: Nat, item: U64) -> Nat !pure { return acc; }\n",
    )
    .unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn iterate_while_rejects_predicate_with_wrong_input() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn pred(s: U64) -> Bool !pure { return true; }\nfn step(s: Nat) -> Nat !pure { return s; }\nfn run(s: Nat) -> Nat !pure { @v: Nat = core::iterate_while(s, &pred, &step); return @v; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(
        error.contains("callback signature mismatch for core::iterate_while"),
        "{error}"
    );
}

#[test]
fn iterate_while_rejects_step_with_wrong_result() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn pred(s: Nat) -> Bool !pure { return true; }\nfn step(s: Nat) -> U64 !pure { return 1u64; }\nfn run(s: Nat) -> Nat !pure { @v: Nat = core::iterate_while(s, &pred, &step); return @v; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(
        error.contains("callback signature mismatch for core::iterate_while"),
        "{error}"
    );
}

#[test]
fn iterate_while_infers_nested_state_from_callback_types() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nexternal keep(value: Result<U64, Text>) -> Bool !pure stable once;\nexternal next(value: Result<U64, Text>) -> Result<U64, Text> !pure stable once;\nfn run() -> Result<U64, Text> !pure { @value: Result<U64, Text> = core::iterate_while(core::ok(7u64), &keep, &next); return @value; }\n",
    )
    .unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn iterate_while_rejects_nested_state_payload_mismatch() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nexternal keep(value: Result<U64, Text>) -> Bool !pure stable once;\nexternal next(value: Result<U64, Text>) -> Result<U64, Text> !pure stable once;\nfn run() -> Result<U64, Text> !pure { @value: Result<U64, Text> = core::iterate_while(core::ok(true), &keep, &next); return @value; }\n",
    )
    .unwrap();

    let error = load_project(dir.path()).unwrap_err();
    let diagnostic = error.diagnostic().expect("structured Result diagnostic");
    assert_eq!(diagnostic.reason_code, "AL3001");
    assert!(diagnostic.message.contains("type mismatch for core::ok"));
}

#[test]
fn iterate_while_accepts_qualified_callbacks() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn run(s: Nat) -> Nat !pure { @v: Nat = core::iterate_while(s, &b::pred, &b::step); return @v; }\n").unwrap();
    fs::write(dir.path().join("src/b.al"), "agentlang 0.1;\nmodule b;\nfn pred(s: Nat) -> Bool !pure { return true; }\nfn step(s: Nat) -> Nat !pure { return s; }\n").unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn choose_rejects_wrong_branch_input_type() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn yes(x: Nat) -> Nat !pure { return x; }\nfn no(x: U64) -> Nat !pure { return 0n; }\nfn pick(x: Nat) -> Nat !pure { @v: Nat = core::choose(true, x, &yes, &no); return @v; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(
        error.contains("callback signature mismatch for core::choose"),
        "{error}"
    );
}

#[test]
fn choose_rejects_non_boolean_condition() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn yes(x: Nat) -> Nat !pure { return x; }\nfn pick(x: Nat) -> Nat !pure { @v: Nat = core::choose(x, x, &yes, &yes); return @v; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(
        error.contains("callback signature mismatch for core::choose"),
        "{error}"
    );
}

#[test]
fn choose_accepts_qualified_branches() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn pick(x: Nat) -> Nat !pure { @v: Nat = core::choose(true, x, &b::yes, &b::yes); return @v; }\n").unwrap();
    fs::write(
        dir.path().join("src/b.al"),
        "agentlang 0.1;\nmodule b;\nfn yes(x: Nat) -> Nat !pure { return x; }\n",
    )
    .unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn case_result_rejects_wrong_error_callback_input() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nenum Fault { Broken }\nfn yes(xs: List<U64>) -> Nat !pure { @n: Nat = core::len(xs); return @n; }\nfn no(reason: U64) -> Nat !pure { return 0n; }\nfn decide(v: Result<List<U64>, Fault>) -> Nat !pure { @n: Nat = core::case_result(v, &yes, &no); return @n; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(
        error.contains("callback signature mismatch for core::case_result"),
        "{error}"
    );
}

#[test]
fn case_result_rejects_non_result_input() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn yes(v: U64) -> Nat !pure { return 0n; }\nfn decide(v: U64) -> Nat !pure { @n: Nat = core::case_result(v, &yes, &yes); return @n; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(
        error.contains("callback signature mismatch for core::case_result"),
        "{error}"
    );
}

#[test]
fn case_result_accepts_nested_payload_and_qualified_callbacks() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nenum Fault { Broken }\nfn decide(v: Result<List<U64>, Fault>) -> Nat !pure { @n: Nat = core::case_result(v, &b::yes, &b::no); return @n; }\n").unwrap();
    fs::write(dir.path().join("src/b.al"), "agentlang 0.1;\nmodule b;\nfn yes(xs: List<U64>) -> Nat !pure { @n: Nat = core::len(xs); return @n; }\nfn no(reason: a::Fault) -> Nat !pure { return 0n; }\n").unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn case_result_infers_nested_result_input_from_callback_types() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn yes(value: U64) -> U64 !pure { return value; }\nfn no(reason: Text) -> U64 !pure { return 0u64; }\nfn decide_ok() -> U64 !pure { @value: U64 = core::case_result(core::ok(7u64), &yes, &no); return @value; }\nfn decide_error(reason: Text) -> U64 !pure { @value: U64 = core::case_result(core::err(reason), &yes, &no); return @value; }\n",
    )
    .unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn case_result_infers_nested_payload_from_qualified_callbacks() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn decide() -> U64 !pure { @value: U64 = core::case_result(core::ok(7u64), &b::yes, &b::no); return @value; }\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/b.al"),
        "agentlang 0.1;\nmodule b;\nfn yes(value: U64) -> U64 !pure { return value; }\nfn no(reason: Text) -> U64 !pure { return 0u64; }\n",
    )
    .unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn case_result_infers_qualified_nominal_payloads() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn decide() -> U64 !pure { @value: U64 = core::case_result(core::ok(b::Value(7u64)), &b::yes, &b::no); return @value; }\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/b.al"),
        "agentlang 0.1;\nmodule b;\nrecord Value { value: U64 }\nrecord Problem { code: U64 }\nfn yes(value: Value) -> U64 !pure { return value.value; }\nfn no(reason: Problem) -> U64 !pure { return reason.code; }\n",
    )
    .unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn case_result_rejects_nested_result_payload_mismatch() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn yes(value: U64) -> U64 !pure { return value; }\nfn no(reason: Unit) -> U64 !pure { return 0u64; }\nfn decide() -> U64 !pure { @value: U64 = core::case_result(core::ok(true), &yes, &no); return @value; }\n",
    )
    .unwrap();

    let error = load_project(dir.path()).unwrap_err();
    let diagnostic = error.diagnostic().expect("structured Result diagnostic");
    assert_eq!(diagnostic.reason_code, "AL3001");
    assert!(diagnostic.message.contains("type mismatch for core::ok"));
}

#[test]
fn result_injection_rejects_mismatched_payload() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn fail(reason: U64) -> Result<Nat, Unit> !pure { @v: Result<Nat, Unit> = core::err(reason); return @v; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("type mismatch for core::err"), "{error}");
}

#[test]
fn result_injection_rejects_non_result_output() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn ok(v: U64) -> U64 !pure { @v: U64 = core::ok(v); return @v; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("type mismatch for core::ok"), "{error}");
}

#[test]
fn result_injection_accepts_qualified_error_type() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn fail(reason: b::Fault) -> Result<List<U64>, b::Fault> !pure { @v: Result<List<U64>, b::Fault> = core::err(reason); return @v; }\n").unwrap();
    fs::write(
        dir.path().join("src/b.al"),
        "agentlang 0.1;\nmodule b;\nenum Fault { Broken }\n",
    )
    .unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn cross_module_call_accepts_canonical_nominal_parameter() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nrecord State { count: U64 }\nfn run(s: State) -> U64 !pure { @v: U64 = b::take(s); return @v; }\n").unwrap();
    fs::write(
        dir.path().join("src/b.al"),
        "agentlang 0.1;\nmodule b;\nfn take(s: a::State) -> U64 !pure { return s.count; }\n",
    )
    .unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn cross_module_call_rejects_different_nominal_parameter() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nrecord State { count: U64 }\nfn run(s: State) -> U64 !pure { @v: U64 = b::take(s); return @v; }\n").unwrap();
    fs::write(dir.path().join("src/b.al"), "agentlang 0.1;\nmodule b;\nrecord State { count: U64 }\nfn take(s: State) -> U64 !pure { return s.count; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("type mismatch for call b::take"), "{error}");
}

#[test]
fn record_constructor_uses_declaration_order_not_field_name_order() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nrecord Item { z: U64, a: Text }\nfn make() -> Item !pure { @v: Item = Item(1u64, \"hello\"); return @v; }\n").unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn record_constructor_rejects_swapped_positional_arguments() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nrecord Item { z: U64, a: Text }\nfn make() -> Item !pure { @v: Item = Item(\"hello\", 1u64); return @v; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(
        error.contains("type mismatch for record constructor Item"),
        "{error}"
    );
}

#[test]
fn record_constructor_rejects_wrong_result_annotation() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nrecord Item { z: U64 }\nfn make() -> U64 !pure { @v: U64 = Item(1u64); return @v; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(
        error.contains("type mismatch for record constructor Item"),
        "{error}"
    );
}

#[test]
fn enum_constructor_resolves_local_tag() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nenum Fault { Broken, Missing }\nfn f() -> Fault !pure { @v: Fault = Fault::Broken(); return @v; }\n").unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn enum_constructor_rejects_missing_tag() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nenum Fault { Broken }\nfn f() -> Fault !pure { @v: Fault = Fault::Missing(); return @v; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("unknown enum tag Fault::Missing"), "{error}");
}

#[test]
fn enum_constructor_rejects_payload() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nenum Fault { Broken }\nfn f() -> Fault !pure { @v: Fault = Fault::Broken(1u64); return @v; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("enum constructor Fault::Broken"), "{error}");
}

#[test]
fn result_node_cannot_be_discarded() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn run() -> Unit !pure { @saved: Result<Unit, Unit> = core::ok(unit); return unit; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("unconsumed Result @saved"), "{error}");
}

#[test]
fn completion_only_dependency_does_not_consume_result() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nexternal mark() -> Unit !pure stable once;\nfn run() -> Unit !pure { @saved: Result<Unit, Unit> = core::ok(unit); @marked: Unit = mark() after @saved; return @marked; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("unconsumed Result @saved"), "{error}");
}

#[test]
fn result_node_consumed_by_return_is_valid() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn run() -> Result<Unit, Unit> !pure { @saved: Result<Unit, Unit> = core::ok(unit); return @saved; }\n").unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn choose_infers_nested_result_argument_from_callback_types() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nexternal yes(value: Result<U64, Text>) -> U64 !pure stable once;\nfn run() -> U64 !pure { @value: U64 = core::choose(true, core::ok(core::add(3u64, 4u64)), &yes, &yes); return @value; }\n",
    )
    .unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn choose_infers_qualified_nominal_payload_from_branches() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn run() -> U64 !pure { @value: U64 = core::choose(true, b::Value(7u64), &b::yes, &b::yes); return @value; }\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/b.al"),
        "agentlang 0.1;\nmodule b;\nrecord Value { value: U64 }\nfn yes(value: Value) -> U64 !pure { return value.value; }\n",
    )
    .unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn direct_return_rejects_choose_with_wrong_branch_result_type() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn branch(value: U64) -> U64 !pure { return value; }\nfn run() -> Nat !pure { return core::choose(true, 7u64, &branch, &branch); }\n",
    )
    .unwrap();

    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(
        error.contains("return type mismatch in run: expected Nat, found U64"),
        "{error}"
    );
}

#[test]
fn direct_return_rejects_case_result_with_wrong_branch_result_type() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn success(value: U64) -> U64 !pure { return value; }\nfn failure(reason: Text) -> U64 !pure { return 0u64; }\nfn run() -> Nat !pure { return core::case_result(core::ok(7u64), &success, &failure); }\n",
    )
    .unwrap();

    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(
        error.contains("return type mismatch in run: expected Nat, found U64"),
        "{error}"
    );
}

#[test]
fn choose_rejects_nested_result_when_branch_input_types_differ() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nexternal number(value: Result<U64, Unit>) -> U64 !pure stable once;\nexternal text(value: Result<Text, Unit>) -> U64 !pure stable once;\nfn run() -> U64 !pure { @value: U64 = core::choose(true, core::ok(7u64), &number, &text); return @value; }\n",
    )
    .unwrap();

    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(
        error.contains("callback signature mismatch for core::choose"),
        "{error}"
    );
}

#[test]
fn choose_callbacks_consume_result_payload() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nexternal yes(x: Result<Unit, Unit>) -> Unit !pure stable once;\nfn run() -> Unit !pure { @saved: Result<Unit, Unit> = core::ok(unit); @v: Unit = core::choose(true, @saved, &yes, &yes); return unit; }\n").unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn result_parameter_cannot_be_silently_dropped() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn run(r: Result<Unit, Unit>) -> Unit !pure { return unit; }\n",
    )
    .unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("unconsumed Result r"), "{error}");
}

#[test]
fn equality_rejects_mismatched_operand_types() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn run() -> Bool !pure { @same: Bool = core::eq(true, 1u64); return @same; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("type mismatch for core::eq"), "{error}");
}

#[test]
fn equality_rejects_opaque_operands() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nopaque Handle;\nfn same(x: Handle, y: Handle) -> Bool !pure { @v: Bool = core::eq(x, y); return @v; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("opaque"), "{error}");
}

#[test]
fn equality_rejects_record_containing_opaque_field() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nopaque Handle;\nrecord Boxed { item: List<Handle> }\nfn same(x: Boxed, y: Boxed) -> Bool !pure { @v: Bool = core::eq(x, y); return @v; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("opaque"), "{error}");
}

#[test]
fn equality_accepts_same_nominal_type_across_modules() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nrecord Item { value: Text }\nfn same(x: Item, y: a::Item) -> Bool !pure { @v: Bool = core::eq(x, y); return @v; }\n").unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn list_length_accepts_projected_record_field() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nrecord Data { values: List<U64> }\nfn count(d: Data) -> Nat !pure { @n: Nat = core::len(d.values); return @n; }\n").unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn binary_numeric_accepts_projected_record_field() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nrecord Point { x: Nat, y: Nat }\nfn sum(p: Point) -> Nat !pure { @v: Nat = core::add(p.x, p.y); return @v; }\n").unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn binary_numeric_rejects_callback() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn keep(value: Nat) -> Nat !pure { return value; }\nfn run(n: Nat) -> Nat !pure { @v: Nat = core::add(n, n, &keep); return @v; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(
        error.contains("callback") || error.contains("type mismatch"),
        "{error}"
    );
}

#[test]
fn checked_arithmetic_accepts_projected_u64_field() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nrecord Amount { value: U64 }\nfn checked(amount: Amount) -> Result<U64, Unit> !pure { @v: Result<U64, Unit> = core::checked_add(amount.value, amount.value); return @v; }\n").unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn direct_call_accepts_nested_record_constructor_argument() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nrecord Item { value: U64 }\nfn keep(item: Item) -> Item !pure { return item; }\nfn run() -> Item !pure { @item: Item = keep(Item(core::add(1u64, 2u64))); return @item; }\n",
    )
    .unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn direct_call_accepts_nested_result_injection_argument() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn keep(value: Result<U64, Unit>) -> Result<U64, Unit> !pure { return value; }\nfn run() -> Result<U64, Unit> !pure { @value: Result<U64, Unit> = keep(core::ok(1u64)); return @value; }\n",
    )
    .unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn direct_call_rejects_nested_record_constructor_argument_type() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nrecord Item { value: U64 }\nfn keep(item: Item) -> Item !pure { return item; }\nfn run() -> Item !pure { @item: Item = keep(Item(\"wrong\")); return @item; }\n",
    )
    .unwrap();
    let error = load_project(dir.path()).unwrap_err();
    let diagnostic = error
        .diagnostic()
        .expect("structured nested constructor diagnostic");
    assert_eq!(diagnostic.reason_code, "AL3001");
    assert!(
        diagnostic
            .message
            .contains("type mismatch for record constructor Item")
    );
}

#[test]
fn return_rejects_mismatched_nested_core_expression_type() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn run() -> Nat !pure { return core::add(1u64, 2u64); }\n",
    )
    .unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("return type mismatch"), "{error}");
    assert!(error.contains("expected Nat, found U64"), "{error}");
}

#[test]
fn nested_result_injections_in_return_use_expected_payload_types() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn run() -> Result<Result<Unit, Unit>, Unit> !pure { return core::ok(core::ok(unit)); }\n",
    )
    .unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn nested_result_injections_in_annotated_nodes_use_expected_payload_types() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn run() -> Result<Result<Unit, Unit>, Unit> !pure { @outer: Result<Result<Unit, Unit>, Unit> = core::ok(core::ok(unit)); return @outer; }\n",
    )
    .unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn nested_result_injection_reports_the_inner_payload_error() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn run() -> Result<Result<Unit, Text>, Unit> !pure { return core::ok(core::err(1u64)); }\n",
    )
    .unwrap();
    let error = load_project(dir.path()).unwrap_err();
    let diagnostic = error
        .diagnostic()
        .expect("structured nested result diagnostic");
    assert_eq!(diagnostic.reason_code, "AL3001");
    assert_eq!(diagnostic.node_id.as_deref(), Some("__return_core_err"));
    assert!(diagnostic.message.contains("type mismatch for core::err"));
}

#[test]
fn return_record_constructor_rejects_a_wrong_field_type() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nrecord Item { value: U64 }\nfn run() -> Item !pure { return Item(\"wrong\"); }\n",
    )
    .unwrap();
    let error = load_project(dir.path()).unwrap_err();
    let diagnostic = error
        .diagnostic()
        .expect("structured record return diagnostic");
    assert_eq!(diagnostic.reason_code, "AL3001");
    assert_eq!(diagnostic.node_id.as_deref(), Some("__return_Item"));
    assert!(
        diagnostic
            .message
            .contains("type mismatch for record constructor Item")
    );
}

#[test]
fn nested_result_return_accepts_a_typed_record_constructor_payload() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nrecord Item { value: U64 }\nfn run() -> Result<Item, Unit> !pure { return core::ok(Item(core::add(1u64, 2u64))); }\n",
    )
    .unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn return_enum_constructor_rejects_a_different_return_type() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nenum Fault { Broken }\nenum Status { Ready }\nfn run() -> Fault !pure { return Status::Ready(); }\n",
    )
    .unwrap();
    let error = load_project(dir.path()).unwrap_err();
    let diagnostic = error
        .diagnostic()
        .expect("structured enum return diagnostic");
    assert_eq!(diagnostic.reason_code, "AL3001");
    assert_eq!(diagnostic.node_id.as_deref(), Some("__return_Status_Ready"));
    assert!(
        diagnostic
            .message
            .contains("type mismatch for enum constructor Status::Ready")
    );
}

#[test]
fn node_accepts_nested_core_expression_argument() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn run(x: U64) -> Bool !pure { @value: Bool = core::not(core::eq(x, x)); return @value; }\n",
    )
    .unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn nested_filter_can_feed_len_with_its_list_type() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn positive(value: U64) -> Bool !pure { return core::gt(value, 0u64); }\nfn count(values: List<U64>) -> Nat !pure { return core::len(core::filter(values, &positive)); }\n",
    )
    .unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn nested_map_can_feed_len_with_its_mapped_type() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn as_bool(value: U64) -> Bool !pure { return core::gt(value, 0u64); }\nfn count(values: List<U64>) -> Nat !pure { return core::len(core::map(values, &as_bool)); }\n",
    )
    .unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn nested_filter_rejects_a_callback_with_the_wrong_element_type() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn accepts(value: Nat) -> Bool !pure { return true; }\nfn count(values: List<U64>) -> Nat !pure { return core::len(core::filter(values, &accepts)); }\n",
    )
    .unwrap();
    let error = load_project(dir.path()).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("callback signature mismatch for nested core::filter")
    );
}

#[test]
fn nested_boolean_expression_rejects_mismatched_comparison_inputs() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn run() -> Bool !pure { @value: Bool = core::not(core::eq(true, 1u64)); return @value; }\n",
    )
    .unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("type mismatch for core::eq"), "{error}");
}

#[test]
fn deeply_nested_core_expressions_are_type_checked() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn run() -> Bool !pure { @value: Bool = core::not(core::eq(core::add(1u64, 2u64), 3u64)); return @value; }\n",
    )
    .unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn deeply_nested_core_expression_type_mismatch_is_rejected() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn run() -> Bool !pure { @value: Bool = core::not(core::eq(core::add(1u64, 2u64), true)); return @value; }\n",
    )
    .unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("type mismatch for core::eq"), "{error}");
}

#[test]
fn parenthesized_nested_expression_is_type_checked() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn run() -> Nat !pure { return (core::add(1u64, 2u64)); }\n",
    )
    .unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("return type mismatch"), "{error}");
    assert!(error.contains("expected Nat, found U64"), "{error}");
}

#[test]
fn parenthesized_nested_expression_argument_is_type_checked() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn run(x: U64) -> Bool !pure { @value: Bool = core::not((core::eq(x, x))); return @value; }\n",
    )
    .unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn cross_module_direct_call_result_can_feed_a_core_boolean_operator() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn run(x: U64) -> Bool !pure { return core::not(b::is_positive(x)); }\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/b.al"),
        "agentlang 0.1;\nmodule b;\nfn is_positive(x: U64) -> Bool !pure { return core::gt(x, 0u64); }\n",
    )
    .unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn cross_module_direct_call_result_type_is_checked_inside_a_core_operator() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn run(x: U64) -> Bool !pure { return core::not(b::as_number(x)); }\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/b.al"),
        "agentlang 0.1;\nmodule b;\nfn as_number(x: U64) -> U64 !pure { return x; }\n",
    )
    .unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("type mismatch for core::not"), "{error}");
}

#[test]
fn nested_direct_call_result_can_feed_a_core_boolean_operator() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn is_positive(x: U64) -> Bool !pure { return core::gt(x, 0u64); }\nfn run(x: U64) -> Bool !pure { return core::not(is_positive(x)); }\n",
    )
    .unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn nested_direct_call_argument_type_is_checked_inside_a_core_operator() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn is_positive(x: U64) -> Bool !pure { return core::gt(x, 0u64); }\nfn run() -> Bool !pure { return core::not(is_positive(true)); }\n",
    )
    .unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("type mismatch for nested call"), "{error}");
}

#[test]
fn nested_direct_call_result_type_is_checked_inside_a_core_operator() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn as_number(x: U64) -> U64 !pure { return x; }\nfn run(x: U64) -> Bool !pure { return core::not(as_number(x)); }\n",
    )
    .unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("type mismatch for core::not"), "{error}");
}

#[test]
fn nested_direct_call_rejects_wrong_argument_type() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn convert(x: Text) -> U64 !pure { return 1u64; }\nfn run() -> U64 !pure { return convert(true); }\n",
    )
    .unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("type mismatch for nested call"), "{error}");
}

#[test]
fn nested_direct_call_participates_in_recursion_check() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn loop() -> Unit !pure { return loop(); }\n",
    )
    .unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("recursive call cycle"), "{error}");
}

#[test]
fn parsed_declarations_nodes_and_references_keep_source_spans() {
    let dir = fixture();
    let source_text = "agentlang 0.1;\nmodule a;\nfn run(x: U64) -> U64 !pure { @sum: U64 = core::add(x, 1u64); return @sum; }\n";
    fs::write(dir.path().join("a.al"), source_text).unwrap();
    let project = load_project(&dir.path().join("a.al")).unwrap();
    let module = &project.modules["a"];
    let function = &module.functions[0];
    let function_start = source_text.find("fn run").unwrap();
    assert_eq!(
        &source_text[function.source_span.byte_start..function.source_span.byte_end],
        source_text[function_start..].trim_end()
    );
    assert_eq!(function.source_span.line_start, 3);
    assert_eq!(function.source_span.column_start, 1);
    let node = &module.bodies[0].nodes[0];
    assert_eq!(
        &source_text[node.source_span.byte_start..node.source_span.byte_end],
        "@sum: U64 = core::add(x, 1u64);"
    );
    assert_eq!(node.source_span.line_start, 3);
    assert_eq!(node.source_span.column_start, 31);
    let callee = module
        .references
        .iter()
        .find(|reference| reference.path == "core::add")
        .unwrap();
    assert_eq!(
        &source_text[callee.source_span.byte_start..callee.source_span.byte_end],
        "core::add"
    );
}

#[test]
fn contract_expression_must_have_boolean_type() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn identity(x: U64) -> U64 !pure ensures x; { return x; }\n",
    )
    .unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("contract type mismatch"), "{error}");
}

#[test]
fn requires_and_ensures_contracts_are_typed_and_retained() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn identity(x: U64) -> U64 !pure requires core::ge(x, 0u64); ensures core::ge(result, x); { return x; }\n",
    )
    .unwrap();
    let project = load_project(dir.path()).unwrap();
    let contracts = &project.modules["a"].contracts;
    assert_eq!(contracts.len(), 2);
    assert_eq!(contracts[0].kind, al_core::ContractKind::Requires);
    assert_eq!(contracts[1].kind, al_core::ContractKind::Ensures);
    assert!(
        contracts[1]
            .value_references
            .iter()
            .any(|reference| reference == "result")
    );
}

#[test]
fn contracts_reject_user_function_calls() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn identity(x: U64) -> U64 !pure ensures core::eq(check(x), x); { return x; }\nfn check(x: U64) -> U64 !pure { return x; }\n",
    )
    .unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(
        error.contains("unsupported contract operation check"),
        "{error}"
    );
}

#[test]
fn requires_contract_cannot_reference_result() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn identity(x: U64) -> U64 !pure requires core::eq(result, x); { return x; }\n",
    )
    .unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(
        error.contains("requires contract cannot reference result"),
        "{error}"
    );
}

#[test]
fn recursive_record_types_are_rejected_with_a_cross_module_cycle_path() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(dir.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nrecord A { next: b::B }\nfn unused() -> Unit !pure { return unit; }\n").unwrap();
    fs::write(dir.path().join("src/b.al"), "agentlang 0.1;\nmodule b;\nrecord B { next: List<a::A> }\nfn unused() -> Unit !pure { return unit; }\n").unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(error.contains("recursive type cycle"), "{error}");
    assert!(error.contains("a::A") && error.contains("b::B"), "{error}");
}

#[test]
fn snapshot_plan_types_and_node_ports_use_canonical_nominal_types() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nrecord Item { value: U64 }\nfn identity(item: Item) -> Item !pure { return item; }\nfn run(item: Item) -> Item !pure { @copy: Item = identity(item); return @copy; }\n",
    )
    .unwrap();
    let project = load_project(dir.path()).unwrap();
    let snapshot = project_snapshot(&project).unwrap();
    let address = NodeAddress {
        function: FunctionAddress {
            module_path: "a".into(),
            function: "run".into(),
        },
        node_id: "copy".into(),
    };
    assert_eq!(
        snapshot.nodes[&address].result_type.as_deref(),
        Some("a::Item")
    );
    assert_eq!(
        snapshot.ports[&al_core::PortAddress {
            owner: al_core::PortOwner::Node(address.clone()),
            kind: al_core::PortKind::Output,
        }]
            .type_name
            .as_deref(),
        Some("a::Item")
    );
    let region = snapshot
        .execution
        .regions
        .values()
        .find(|region| region.address.function.function == "run")
        .unwrap();
    assert_eq!(region.plan_types[&address], "a::Item");
}

#[test]
fn project_snapshot_indexes_calls_ports_contracts_and_execution_regions() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn high(x: U64) -> Bool !pure ensures core::ge(x, 0u64); { return core::gt(x, 10u64); }\nfn count(xs: List<U64>) -> Nat !pure { @kept: List<U64> = core::filter(xs, &a::high); @size: Nat = core::len(@kept) after @kept; return @size; }\n",
    )
    .unwrap();
    let project = load_project(dir.path()).unwrap();
    let snapshot = project_snapshot(&project).unwrap();
    let high = FunctionAddress {
        module_path: "a".into(),
        function: "high".into(),
    };
    let count = FunctionAddress {
        module_path: "a".into(),
        function: "count".into(),
    };
    let filter = NodeAddress {
        function: count.clone(),
        node_id: "kept".into(),
    };
    assert!(snapshot.module_index.contains_key("a"));
    assert!(snapshot.symbol_index.contains_key("a::high"));
    assert!(
        snapshot
            .callback_slots
            .iter()
            .any(|slot| slot.call_site == filter && slot.target == "a::high")
    );
    assert!(
        snapshot.reverse_dependencies[&DeclarationAddress::Function(high.clone())]
            .contains(&DeclarationAddress::Function(count.clone()))
    );
    assert!(
        snapshot
            .edges
            .iter()
            .any(|edge| edge.kind == SnapshotEdgeKind::Completion
                && edge.from == "@kept"
                && edge.to == "@size")
    );
    assert!(
        snapshot
            .contract_references
            .iter()
            .any(|reference| reference.owner == high && reference.path == "core::ge")
    );
    assert!(
        snapshot
            .ports
            .values()
            .any(|port| port.type_name.as_deref() == Some("List<U64>"))
    );
    assert!(
        snapshot
            .execution
            .regions
            .values()
            .all(|region| region.domain == ExecutionDomain::Compute)
    );
    assert!(snapshot.execution.transfer_points.is_empty());
    assert!(
        snapshot
            .execution
            .call_sites
            .iter()
            .all(|call| call.domain == ExecutionDomain::Compute)
    );
    let high_region = snapshot
        .execution
        .regions
        .values()
        .find(|region| region.address.function == high)
        .unwrap();
    assert!(high_region.plan_types.values().any(|ty| ty == "Bool"));
    assert_eq!(high_region.source_ids.len(), high_region.plan_types.len());
    let count_region = snapshot
        .execution
        .regions
        .values()
        .find(|region| region.address.function == count)
        .unwrap();
    assert_eq!(count_region.plan_types[&filter], "List<U64>");
    assert!(count_region.plan_types.values().any(|ty| ty == "Nat"));
    assert_eq!(count_region.source_ids.len(), count_region.plan_types.len());
}

#[test]
fn relational_region_rejects_compute_calls_without_a_bridge() {
    for domain_clause in ["domain compute ", ""] {
        let dir = fixture();
        fs::write(
            dir.path().join("AgentLang.toml"),
            "[project]\nlanguage = \"0.2\"\nsources = [\"src\"]\n",
        )
        .unwrap();
        fs::write(
            dir.path().join("src/a.al"),
            format!(
                "agentlang 0.2;\nmodule a;\nfn compute_value(value: U64) -> U64 !pure {domain_clause}{{ return value; }}\nfn query(value: U64) -> U64 !pure domain relational {{ @result: U64 = compute_value(value); return @result; }}\n"
            ),
        )
        .unwrap();

        let error = load_project(dir.path()).unwrap_err();
        let diagnostic = error.diagnostic().expect("structured domain diagnostic");
        assert_eq!(diagnostic.reason_code, "AL4003");
        assert_eq!(diagnostic.symbol_path.as_deref(), Some("a::query"));
        assert_eq!(diagnostic.node_id.as_deref(), Some("result"));
        assert_eq!(diagnostic.related.len(), 1);
    }
}

#[test]
fn return_rejects_mismatched_nested_result_injection() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn run() -> Result<Nat, Unit> !pure { return core::ok(1u64); }\n",
    )
    .unwrap();

    let error = load_project(dir.path()).unwrap_err();
    let diagnostic = error.diagnostic().expect("structured result diagnostic");
    assert_eq!(diagnostic.reason_code, "AL3001");
    assert_eq!(diagnostic.node_id.as_deref(), Some("__return_core_ok"));
    assert!(diagnostic.message.contains("type mismatch for core::ok"));
}

#[test]
fn return_accepts_nested_result_injections_with_expected_types() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn success() -> Result<U64, Text> !pure { return core::ok(1u64); }\nfn failure(reason: Text) -> Result<U64, Text> !pure { return (core::err(reason)); }\n",
    )
    .unwrap();

    load_project(dir.path()).unwrap();
}

#[test]
fn relational_plan_cannot_be_passed_to_core_filter_as_a_host_list() {
    let dir = fixture();
    fs::write(
        dir.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.2\"\nsources = [\"src\"]\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/query.al"),
        "agentlang 0.2;\nmodule query;\nopaque Relation;\nfn keep(value: U64) -> Bool !pure { return true; }\nexternal scan() -> Relation<U64> !{read(rows)} stable once;\nfn run() -> List<U64> !{read(rows)} domain relational { @plan: Relation<U64> = scan(); @filtered: List<U64> = core::filter(@plan, &keep); return @filtered; }\n",
    )
    .unwrap();

    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(
        error.contains("callback signature mismatch for core::filter"),
        "unexpected diagnostic: {error}"
    );
}

#[test]
fn relational_caller_specializes_non_null_boolean_core_expression() {
    let dir = fixture();
    fs::write(
        dir.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.2\"\nsources = [\"src\"]\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/model.al"),
        "agentlang 0.2;\nmodule model;\nrecord Entry { published: Bool, archived: Bool }\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/rules.al"),
        "agentlang 0.2;\nmodule rules;\nfn is_unpublished(entry: model::Entry) -> Bool !pure { return core::and(entry.published, core::or(entry.archived, core::implies(entry.published, core::not(entry.archived)))); }\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/query.al"),
        "agentlang 0.2;\nmodule query;\nfn predicate(entry: model::Entry) -> Bool !pure domain relational { @visible: Bool = rules::is_unpublished(entry); return @visible; }\n",
    )
    .unwrap();

    let project = load_project(dir.path()).unwrap();
    let snapshot = project_snapshot(&project).unwrap();
    let predicate = snapshot
        .execution
        .regions
        .values()
        .find(|region| region.address.function.function == "is_unpublished")
        .unwrap();
    assert_eq!(predicate.domain, ExecutionDomain::Compute);
    assert_eq!(
        predicate.domain_constraints,
        [ExecutionDomain::Compute, ExecutionDomain::Relational].into()
    );
}

#[test]
fn nested_relational_return_call_infers_its_execution_domain() {
    let dir = fixture();
    fs::write(
        dir.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.2\"\nsources = [\"src\"]\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/query.al"),
        "agentlang 0.2;\nmodule rel;\nexternal collect() -> Result<List<U64>, Unit> !{read(rows)} stable once;\nfn query() -> Result<Result<List<U64>, Unit>, Unit> !{read(rows)} { return core::ok(rel::collect()); }\n",
    )
    .unwrap();

    let project = load_project(dir.path()).unwrap();
    let snapshot = project_snapshot(&project).unwrap();
    let region = snapshot
        .execution
        .regions
        .values()
        .find(|region| region.address.function.function == "query")
        .unwrap();
    assert_eq!(region.domain, ExecutionDomain::Relational);
}

#[test]
fn explicit_compute_rejects_nested_relational_return_call() {
    let dir = fixture();
    fs::write(
        dir.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.2\"\nsources = [\"src\"]\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/query.al"),
        "agentlang 0.2;\nmodule rel;\nexternal collect() -> Result<List<U64>, Unit> !{read(rows)} stable once;\nfn query() -> Result<Result<List<U64>, Unit>, Unit> !{read(rows)} domain compute { return core::ok(rel::collect()); }\n",
    )
    .unwrap();

    let error = load_project(dir.path()).unwrap_err();
    assert_eq!(error.diagnostic().unwrap().reason_code, "AL4001");
}

#[test]
fn direct_call_accepts_enum_constructor_argument() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nenum Fault { Broken, Missing }\nfn accept(fault: Fault) -> Fault !pure { return fault; }\nfn run() -> Fault !pure { return accept(Fault::Broken()); }\n",
    )
    .unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn direct_call_rejects_enum_constructor_argument_type_mismatch() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nenum Fault { Broken }\nenum State { Ready }\nfn accept(fault: Fault) -> Fault !pure { return fault; }\nfn run() -> Fault !pure { return accept(State::Ready()); }\n",
    )
    .unwrap();
    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(
        error.contains("type mismatch for enum constructor State::Ready"),
        "{error}"
    );
}

#[test]
fn nested_result_return_accepts_an_enum_constructor_payload() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nenum Fault { Broken, Missing }\nfn run() -> Result<Fault, Unit> !pure { return core::ok(Fault::Broken()); }\n",
    )
    .unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn relational_plan_cannot_be_passed_to_core_map_as_a_host_list() {
    let dir = fixture();
    fs::write(
        dir.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.2\"\nsources = [\"src\"]\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/query.al"),
        "agentlang 0.2;\nmodule query;\nopaque Relation;\nfn identity(value: U64) -> U64 !pure { return value; }\nexternal scan() -> Relation<U64> !{read(rows)} stable once;\nfn run() -> List<U64> !{read(rows)} domain relational { @plan: Relation<U64> = scan(); @mapped: List<U64> = core::map(@plan, &identity); return @mapped; }\n",
    )
    .unwrap();

    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(
        error.contains("callback signature mismatch for core::map"),
        "unexpected diagnostic: {error}"
    );
}

#[test]
fn direct_return_accepts_higher_order_operations_with_inferred_result_types() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn branch(value: U64) -> U64 !pure { return value; }\nfn success(value: U64) -> U64 !pure { return value; }\nfn failure(reason: Unit) -> U64 !pure { return 0u64; }\nfn step(acc: U64, item: U64) -> U64 !pure { return acc; }\nfn keep(value: U64) -> Bool !pure { return true; }\nfn next(value: U64) -> U64 !pure { return value; }\nfn choose_run() -> U64 !pure { return core::choose(true, 1u64, &branch, &branch); }\nfn case_run() -> U64 !pure { return core::case_result(core::ok(1u64), &success, &failure); }\nfn fold_run(values: List<U64>) -> U64 !pure { return core::fold(values, 0u64, &step); }\nfn iterate_run(value: U64) -> U64 !pure { return core::iterate_while(value, &keep, &next); }\n",
    )
    .unwrap();

    load_project(dir.path()).unwrap();
}

#[test]
fn direct_return_rejects_map_with_wrong_result_type() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn convert(value: U64) -> U64 !pure { return value; }\nfn run(values: List<U64>) -> List<Nat> !pure { return core::map(values, &convert); }\n",
    )
    .unwrap();

    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(
        error.contains("return type mismatch in run: expected List<Nat>, found List<U64>"),
        "{error}"
    );
}

#[test]
fn direct_return_rejects_filter_with_wrong_result_type() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn keep(value: U64) -> Bool !pure { return true; }\nfn run(values: List<U64>) -> List<Nat> !pure { return core::filter(values, &keep); }\n",
    )
    .unwrap();

    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(
        error.contains("return type mismatch in run: expected List<Nat>, found List<U64>"),
        "{error}"
    );
}

#[test]
fn direct_return_rejects_fold_with_wrong_result_type() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn step(acc: U64, item: U64) -> U64 !pure { return acc; }\nfn run(values: List<U64>) -> Nat !pure { return core::fold(values, 0u64, &step); }\n",
    )
    .unwrap();

    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(
        error.contains("return type mismatch in run: expected Nat, found U64"),
        "{error}"
    );
}

#[test]
fn direct_return_rejects_iterate_while_with_wrong_result_type() {
    let dir = fixture();
    write_manifest(dir.path(), "\"src\"", None);
    fs::write(
        dir.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn keep(value: U64) -> Bool !pure { return true; }\nfn step(value: U64) -> U64 !pure { return value; }\nfn run(value: U64) -> Nat !pure { return core::iterate_while(value, &keep, &step); }\n",
    )
    .unwrap();

    let error = load_project(dir.path()).unwrap_err().to_string();
    assert!(
        error.contains("return type mismatch in run: expected Nat, found U64"),
        "{error}"
    );
}
