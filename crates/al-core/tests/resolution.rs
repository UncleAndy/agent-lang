use al_core::{Error, load_project, project_semantic_revision, render_module, semantic_revision};
use std::fs;
use std::path::PathBuf;

fn graph_node_semantics(node: &al_core::GraphNode) -> String {
    let argument_calls = node
        .argument_calls
        .iter()
        .map(|call| call.as_ref().map(graph_node_semantics))
        .collect::<Vec<_>>();
    let nested_calls = node
        .nested_calls
        .iter()
        .map(graph_node_semantics)
        .collect::<Vec<_>>();
    format!(
        "{}|{}|{}|{}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}",
        node.id,
        node.result_type,
        node.callee,
        node.argument_count,
        node.argument_values,
        argument_calls,
        nested_calls,
        node.arguments,
        node.callbacks,
        node.after
    )
}

fn module_semantics(module: &al_core::Module) -> String {
    let mut lines = vec![format!("module {}", module.name)];
    for (kind, signatures) in [("fn", &module.functions), ("external", &module.external)] {
        for signature in signatures {
            lines.push(format!(
                "{kind} {} {:?} {:?} {} {} {:?} {:?}",
                signature.name,
                signature.args,
                signature.arg_types,
                signature.returns,
                signature.pure,
                signature.effects,
                signature.behavior
            ));
        }
    }
    lines.push(format!("types={:?}", module.declared_types));
    lines.push(format!("records={:?}", module.records));
    lines.push(format!("enums={:?}", module.enums));
    lines.push(format!("opaque={:?}", module.opaque_types));
    for body in &module.bodies {
        lines.push(format!(
            "body {} {} {:?} {:?} {} {:?}",
            body.function,
            body.return_type,
            body.parameters,
            body.parameter_types,
            body.return_expression,
            body.return_references
        ));
        lines.extend(body.nodes.iter().map(graph_node_semantics));
        lines.extend(body.return_call.iter().map(graph_node_semantics));
        lines.extend(body.return_calls.iter().map(graph_node_semantics));
    }
    let mut contracts = module
        .contracts
        .iter()
        .map(|clause| format!("{:?} {} {}", clause.kind, clause.owner, clause.expression))
        .collect::<Vec<_>>();
    contracts.sort();
    lines.extend(contracts);
    let mut references = module
        .references
        .iter()
        .map(|reference| reference.path.clone())
        .collect::<Vec<_>>();
    references.sort();
    lines.extend(references);
    lines.join("\n")
}

#[test]
fn unresolved_symbol_reports_stable_code_and_exact_source_location() {
    let dir = tempfile::tempdir().unwrap();
    let source = "agentlang 0.1;\nmodule a;\nfn run() -> Unit !pure { @value: Unit = missing(); return unit; }\n";
    let path = dir.path().join("a.al");
    fs::write(&path, source).unwrap();
    let error = load_project(&path).unwrap_err();
    let diagnostic = error.diagnostic().expect("structured diagnostic");
    assert_eq!(diagnostic.reason_code, "AL2001");
    assert_eq!(diagnostic.symbol_path.as_deref(), Some("missing"));
    assert_eq!(
        &source[diagnostic.primary.span.byte_start..diagnostic.primary.span.byte_end],
        "missing"
    );
    assert_eq!(diagnostic.primary.path, path);
}

#[test]
fn semantic_revision_ignores_source_line_movement() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.al");
    let source = "agentlang 0.1;\nmodule a;\nfn run(value: U64) -> U64 !pure { return value; }\n";
    fs::write(&path, source).unwrap();
    let first = al_core::semantic_revision(&load_project(&path).unwrap().modules["a"]);
    fs::write(&path, source.replace("fn run", "\n\nfn run")).unwrap();
    let second = al_core::semantic_revision(&load_project(&path).unwrap().modules["a"]);
    assert_eq!(first, second);
}

#[test]
fn published_examples_and_split_fixture_resolve_without_providers() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    for example in ["alerts.al", "euclid.al", "order.al", "peak.al"] {
        let path = root.join("docs/v0.1/examples").join(example);
        load_project(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    }
    let split = root.join("examples/split-alerts");
    let project = load_project(&split).unwrap();
    assert_eq!(project.modules.len(), 2);
}

#[test]
fn reciprocal_module_type_references_are_not_a_cycle() {
    let dir = tempfile::tempdir().unwrap();
    let source_root = dir.path().join("src");
    fs::create_dir(&source_root).unwrap();
    fs::write(
        dir.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.1\"\nsources = [\"src\"]\n",
    )
    .unwrap();
    fs::write(
        source_root.join("a.al"),
        "agentlang 0.1;\nmodule a;\nopaque A;\nexternal accept_b(value: b::B) -> Unit !pure stable once;\n",
    )
    .unwrap();
    fs::write(
        source_root.join("b.al"),
        "agentlang 0.1;\nmodule b;\nopaque B;\nexternal accept_a(value: a::A) -> Unit !pure stable once;\n",
    )
    .unwrap();
    load_project(dir.path()).unwrap();
}

#[test]
fn empty_record_is_rejected_by_the_published_grammar() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("empty.al");
    fs::write(
        &path,
        "agentlang 0.1;\nmodule empty;\nrecord Empty {}\nfn run() -> Unit !pure { return unit; }\n",
    )
    .unwrap();
    let error = load_project(&path).unwrap_err();
    assert!(matches!(error, Error::Syntax(_, _)), "{error}");
}

#[test]
fn node_type_errors_have_stable_location_and_related_signature() {
    let dir = tempfile::tempdir().unwrap();
    let source = "agentlang 0.1;\nmodule a;\nexternal consume(value: Text) -> Unit !pure stable once;\nfn run(value: U64) -> Unit !pure { @sent: Unit = consume(value); return @sent; }\n";
    let path = dir.path().join("a.al");
    fs::write(&path, source).unwrap();
    let error = load_project(&path).unwrap_err();
    let Error::Diagnostic(diagnostic) = error else {
        panic!("expected structured diagnostic, got {error}");
    };
    assert_eq!(diagnostic.reason_code, "AL3001");
    assert_eq!(diagnostic.symbol_path.as_deref(), Some("a::run"));
    assert_eq!(diagnostic.node_id.as_deref(), Some("sent"));
    assert_eq!(
        &source[diagnostic.primary.span.byte_start..diagnostic.primary.span.byte_end],
        "@sent: Unit = consume(value);"
    );
    assert_eq!(diagnostic.related.len(), 1);
    assert_eq!(diagnostic.related[0].span.line_start, 3);
}

#[test]
fn project_semantic_revision_includes_transitive_referenced_modules() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("src");
    fs::create_dir_all(&source).unwrap();
    fs::write(
        dir.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.1\"\nsources = [\"src\"]\n",
    )
    .unwrap();
    fs::write(
        source.join("a.al"),
        "agentlang 0.1;\nmodule a;\nfn run(value: U64) -> Bool !pure { return b::positive(value); }\n",
    )
    .unwrap();
    fs::write(
        source.join("b.al"),
        "agentlang 0.1;\nmodule b;\nfn positive(value: U64) -> Bool !pure { return c::positive(value); }\n",
    )
    .unwrap();
    let helper = "agentlang 0.1;\nmodule c;\nfn positive(value: U64) -> Bool !pure { return core::gt(value, 0u64); }\n";
    fs::write(source.join("c.al"), helper).unwrap();
    let first_project = load_project(dir.path()).unwrap();
    let local_revision = semantic_revision(&first_project.modules["a"]);
    let first = project_semantic_revision(&first_project, "a").unwrap();

    fs::write(
        source.join("c.al"),
        helper.replace("core::gt(value, 0u64)", "core::ge(value, 1u64)"),
    )
    .unwrap();
    let second_project = load_project(dir.path()).unwrap();
    assert_eq!(
        semantic_revision(&second_project.modules["a"]),
        local_revision
    );
    let second = project_semantic_revision(&second_project, "a").unwrap();
    assert_ne!(first, second);
}

#[test]
fn semantic_revision_ignores_expression_whitespace() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.al");
    let source = "agentlang 0.1;\nmodule a;\nfn run(x: U64) -> U64 !pure ensures core::ge(result, x); { return core::add(x, 1u64); }\n";
    fs::write(&path, source).unwrap();
    let first = semantic_revision(&load_project(&path).unwrap().modules["a"]);
    let formatted = source
        .replace("core::add(x, 1u64)", "(core::add( x , 1u64 ))")
        .replace("core::ge(result, x)", "core::ge( result , x )");
    fs::write(&path, formatted).unwrap();
    let second = semantic_revision(&load_project(&path).unwrap().modules["a"]);
    assert_eq!(first, second);
}

#[test]
fn semantic_revision_ignores_node_argument_parentheses() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.al");
    let source = "agentlang 0.1;\nmodule a;\nfn run(x: U64) -> U64 !pure { @sum: U64 = core::add(x, 1u64); return @sum; }\n";
    fs::write(&path, source).unwrap();
    let first = semantic_revision(&load_project(&path).unwrap().modules["a"]);
    let formatted = source.replace("core::add(x, 1u64)", "core::add((x), 1u64)");
    fs::write(&path, formatted).unwrap();
    let second = semantic_revision(&load_project(&path).unwrap().modules["a"]);
    assert_eq!(first, second);
}

#[test]
fn semantic_revision_changes_when_an_expression_literal_changes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.al");
    let source = "agentlang 0.1;\nmodule a;\nfn run(x: U64) -> U64 !pure { @sum: U64 = core::add(x, 1u64); return @sum; }\n";
    fs::write(&path, source).unwrap();
    let first = al_core::semantic_revision(&load_project(&path).unwrap().modules["a"]);
    fs::write(&path, source.replace("1u64", "2u64")).unwrap();
    let second = al_core::semantic_revision(&load_project(&path).unwrap().modules["a"]);
    assert_ne!(first, second);
}

#[test]
fn semantic_revision_changes_when_a_contract_changes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.al");
    let source = "agentlang 0.1;\nmodule a;\nfn run(x: U64) -> U64 !pure ensures core::eq(result, x); { return x; }\n";
    fs::write(&path, source).unwrap();
    let first = al_core::semantic_revision(&load_project(&path).unwrap().modules["a"]);
    fs::write(&path, source.replace("result, x", "result, 1u64")).unwrap();
    let second = al_core::semantic_revision(&load_project(&path).unwrap().modules["a"]);
    assert_ne!(first, second);
}

#[test]
fn semantic_revision_changes_when_external_behavior_changes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.al");
    let source = "agentlang 0.1;\nmodule a;\nexternal fetch() -> Text !pure stable once;\nfn run() -> Unit !pure { return unit; }\n";
    fs::write(&path, source).unwrap();
    let first = semantic_revision(&load_project(&path).unwrap().modules["a"]);
    fs::write(&path, source.replace("stable once", "variable once")).unwrap();
    let second = semantic_revision(&load_project(&path).unwrap().modules["a"]);
    assert_ne!(first, second);
}

#[test]
fn return_type_errors_have_stable_function_location() {
    let dir = tempfile::tempdir().unwrap();
    let source = "agentlang 0.1;\nmodule a;\nfn run(value: U64) -> Text !pure { return value; }\n";
    let path = dir.path().join("a.al");
    fs::write(&path, source).unwrap();
    let error = load_project(&path).unwrap_err();
    let Error::Diagnostic(diagnostic) = error else {
        panic!("expected structured diagnostic, got {error}");
    };
    assert_eq!(diagnostic.reason_code, "AL3002");
    assert_eq!(diagnostic.symbol_path.as_deref(), Some("a::run"));
    assert_eq!(
        &source[diagnostic.primary.span.byte_start..diagnostic.primary.span.byte_end],
        "value"
    );
}

#[test]
fn parse_print_parse_preserves_all_fixture_graph_revisions() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut fixtures = ["alerts.al", "euclid.al", "order.al", "peak.al"]
        .into_iter()
        .map(|name| root.join("docs/v0.1/examples").join(name))
        .collect::<Vec<_>>();
    fixtures.push(root.join("examples/split-alerts"));
    for fixture in fixtures {
        let original_project = load_project(&fixture).unwrap();
        let directory = tempfile::tempdir().unwrap();
        let source_root = directory.path().join("src");
        fs::create_dir(&source_root).unwrap();
        fs::write(
            directory.path().join("AgentLang.toml"),
            "[project]\nlanguage = \"0.1\"\nsources = [\"src\"]\n",
        )
        .unwrap();
        for (index, module) in original_project.modules.values().enumerate() {
            fs::write(
                source_root.join(format!("module-{index}.al")),
                render_module(module).unwrap(),
            )
            .unwrap();
        }
        let reparsed = load_project(directory.path()).unwrap();
        for module in original_project.modules.values() {
            let reparsed_module = &reparsed.modules[&module.name];
            assert_eq!(
                module_semantics(module),
                module_semantics(reparsed_module),
                "round trip changed graph {} from {}",
                module.name,
                fixture.display()
            );
            assert_eq!(
                semantic_revision(module),
                semantic_revision(reparsed_module),
                "round trip changed revision {} from {}",
                module.name,
                fixture.display()
            );
        }
    }
}
