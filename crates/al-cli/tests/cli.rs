use std::process::{Command, Output};
fn al(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_al"))
        .args(args)
        .output()
        .unwrap()
}
#[test]
fn interface() {
    let help = al(&["--help"]);
    assert!(help.status.success());
    let help_text = String::from_utf8(help.stdout).unwrap();
    assert!(help_text.contains("check"));
    assert!(help_text.contains("--edits EDITS.json"));
    assert!(help_text.contains("notes diff CURRENT.hum PROPOSED.hum"));
    let version = al(&["--version"]);
    assert!(version.status.success());
    assert!(
        String::from_utf8(version.stdout)
            .unwrap()
            .contains(env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(al(&["unknown"]).status.code(), Some(2));
}
#[test]
fn check_reports_a_project() {
    let temp = tempfile::tempdir().unwrap();
    std::fs::create_dir(temp.path().join("src")).unwrap();
    std::fs::write(
        temp.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.1\"\nsources = [\"src\"]\n",
    )
    .unwrap();
    std::fs::write(
        temp.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\n\nfn f() -> Unit !pure {\n    return unit;\n}\n",
    )
    .unwrap();
    let check = al(&["check", "--json", temp.path().to_str().unwrap()]);
    assert!(check.status.success(), "{:?}", check);
    let json: serde_json::Value = serde_json::from_slice(&check.stdout).unwrap();
    assert_eq!(json["schema"], 1);
    assert_eq!(json["level"], "partial-semantic");
    assert_eq!(json["modules"], 1);
    assert_eq!(json["valid"], true);
}
#[test]
fn missing_manifest_is_an_error() {
    let out = al(&["modules", "/definitely/missing"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    assert!(
        String::from_utf8(out.stderr)
            .unwrap()
            .contains("missing AgentLang.toml")
    );
}

#[test]
fn callers_reports_qualified_callback_site() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/split-alerts");
    let output = al(&["callers", "--json", root, "filters::high"]);
    assert!(output.status.success(), "{:?}", output);
    let response: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(response["schema"], 1);
    assert_eq!(response["target"], "filters::high");
    assert_eq!(response["sites"][0]["function"], "count_high");
    assert_eq!(response["sites"][0]["node"], "kept");
    assert_eq!(response["sites"][0]["callback"], true);
}

#[test]
fn impact_reports_transitive_dependents() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/split-alerts");
    let output = al(&["impact", "--json", root, "filters::high"]);
    assert!(output.status.success(), "{:?}", output);
    let response: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(response["schema"], 1);
    assert_eq!(response["affected"].as_array().unwrap().len(), 4);
    assert_eq!(response["affected"][0], "alerts::count_high");
}

#[test]
fn describe_reports_signature_and_graph_node() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/split-alerts");
    let output = al(&["describe", "--json", root, "alerts::count_high"]);
    assert!(output.status.success(), "{:?}", output);
    let response: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(response["schema"], 1);
    assert_eq!(response["signature"]["returns"], "Nat");
    assert_eq!(response["nodes"][0]["id"], "kept");
    assert_eq!(response["nodes"][0]["callbacks"][0], "filters::high");
}

#[test]
fn strict_notes_check_rejects_orphan_without_changing_semantic_check() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("a.al"),
        "agentlang 0.1;\nmodule a;\nfn f() -> Unit !pure { return unit; }\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("a.hum"), "version = 1\nmodule = \"a\"\n[[note]]\ntarget = \"f/@missing\"\nlocale = \"en\"\nauthor = \"agent\"\ntitle = \"Old\"\nwhy = \"Stale\"\n").unwrap();
    let source = dir.path().join("a.al");
    let path = source.to_str().unwrap();
    assert!(al(&["check", path]).status.success());
    let notes = al(&["notes", "check", "--strict", path]);
    assert!(!notes.status.success());
    assert!(String::from_utf8_lossy(&notes.stderr).contains("orphan"));
}

#[test]
fn notes_diff_shows_proposal_without_modifying_either_file() {
    let dir = tempfile::tempdir().unwrap();
    let current = dir.path().join("current.hum");
    let proposed = dir.path().join("proposed.hum");
    let current_text = "version = 1\nmodule = \"a\"\n[[note]]\ntitle = \"Existing title\"\n";
    let proposed_text = "version = 1\nmodule = \"a\"\n[[note]]\ntitle = \"Proposed title\"\n";
    std::fs::write(&current, current_text).unwrap();
    std::fs::write(&proposed, proposed_text).unwrap();

    let output = al(&[
        "notes",
        "diff",
        current.to_str().unwrap(),
        proposed.to_str().unwrap(),
    ]);

    assert!(output.status.success(), "{:?}", output);
    let diff = String::from_utf8(output.stdout).unwrap();
    assert!(diff.contains("-title = \"Existing title\""), "{diff}");
    assert!(diff.contains("+title = \"Proposed title\""), "{diff}");
    assert_eq!(std::fs::read_to_string(current).unwrap(), current_text);
    assert_eq!(std::fs::read_to_string(proposed).unwrap(), proposed_text);
}

#[test]
fn notes_diff_reports_identical_proposal() {
    let dir = tempfile::tempdir().unwrap();
    let current = dir.path().join("current.hum");
    let proposed = dir.path().join("proposed.hum");
    std::fs::write(&current, "version = 1\nmodule = \"a\"\n").unwrap();
    std::fs::write(&proposed, "version = 1\nmodule = \"a\"\n").unwrap();

    let output = al(&[
        "notes",
        "diff",
        current.to_str().unwrap(),
        proposed.to_str().unwrap(),
    ]);

    assert!(output.status.success(), "{:?}", output);
    assert!(String::from_utf8_lossy(&output.stdout).contains("No changes"));
}

#[test]
fn notes_diff_reports_missing_proposal() {
    let dir = tempfile::tempdir().unwrap();
    let current = dir.path().join("current.hum");
    let missing = dir.path().join("missing.hum");
    std::fs::write(&current, "version = 1\n").unwrap();

    let output = al(&[
        "notes",
        "diff",
        current.to_str().unwrap(),
        missing.to_str().unwrap(),
    ]);

    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("missing.hum"));
}

#[test]
fn view_export_creates_human_first_html_for_split_project() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/split-alerts");
    let dir = tempfile::tempdir().unwrap();
    let export = dir.path().join("view.html");
    let output = al(&["view", "--export", root, export.to_str().unwrap()]);
    assert!(output.status.success(), "{:?}", output);
    let html = std::fs::read_to_string(export).unwrap();
    assert!(html.contains("Подсчёт и публикация"), "{html}");
    assert!(html.contains("Порог отбора"), "{html}");
    assert!(html.contains("Explanations only"));
}

#[test]
fn view_export_loads_presentation_layout_sidecar() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/split-alerts");
    let dir = tempfile::tempdir().unwrap();
    let layout = dir.path().join("presentation.json");
    let export = dir.path().join("view.html");
    std::fs::write(
        &layout,
        r#"{"schema":1,"positions":{"flow":{"alerts::run::report":{"x":135,"y":246}},"data":{"alerts::run::report":{"x":357,"y":468}}}}"#,
    )
    .unwrap();

    let output = al(&[
        "view",
        "--export",
        root,
        export.to_str().unwrap(),
        "--layout",
        layout.to_str().unwrap(),
    ]);

    assert!(output.status.success(), "{:?}", output);
    let html = std::fs::read_to_string(export).unwrap();
    assert!(html.contains(
        "data-layout-projection=\"flow\" data-layout-address=\"alerts::run::report\" data-layout-x=\"135\" data-layout-y=\"246\""
    ));
    assert!(html.contains(
        "data-layout-projection=\"data\" data-layout-address=\"alerts::run::report\" data-layout-x=\"357\" data-layout-y=\"468\""
    ));
}

#[test]
fn view_export_rejects_invalid_presentation_layout_sidecar() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/split-alerts");
    let dir = tempfile::tempdir().unwrap();
    let layout = dir.path().join("invalid-presentation.json");
    let export = dir.path().join("view.html");
    std::fs::write(&layout, r#"{"schema":2,"positions":{"flow":{}}}"#).unwrap();

    let output = al(&[
        "view",
        "--export",
        root,
        export.to_str().unwrap(),
        "--layout",
        layout.to_str().unwrap(),
    ]);

    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("unsupported presentation layout schema")
    );
    assert!(!export.exists());
}

#[test]
fn graph_distinguishes_data_completion_and_return_barrier() {
    let root = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/v0.1/examples/order.al"
    );
    let output = al(&["graph", "--json", root, "order::snapshot"]);
    assert!(output.status.success(), "{:?}", output);
    let graph: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(graph["schema"], 1);
    assert_eq!(graph["target"], "order::snapshot");
    assert_eq!(graph["nodes"].as_array().unwrap().len(), 2);
    let edges = graph["edges"].as_array().unwrap();
    assert!(edges.iter().any(|edge| edge["from"] == "@before"
        && edge["to"] == "@marked"
        && edge["kind"] == "completion"));
    assert!(
        edges.iter().any(|edge| edge["from"] == "@before"
            && edge["to"] == "return"
            && edge["kind"] == "data")
    );
    assert!(edges.iter().any(|edge| edge["from"] == "@marked"
        && edge["to"] == "return"
        && edge["kind"] == "barrier"));
}

#[test]
fn graph_preserves_parameter_and_callback_identity() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/split-alerts");
    let output = al(&["graph", "--json", root, "alerts::count_high"]);
    assert!(output.status.success(), "{:?}", output);
    let graph: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(
        graph["edges"]
            .as_array()
            .unwrap()
            .iter()
            .any(|edge| edge["from"] == "xs" && edge["to"] == "@kept" && edge["kind"] == "data")
    );
    assert_eq!(graph["nodes"][0]["callbacks"][0], "filters::high");
    assert!(
        !graph["edges"]
            .as_array()
            .unwrap()
            .iter()
            .any(|edge| edge["from"] == "filters::high")
    );
}

#[test]
fn graph_without_target_returns_all_function_bodies() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/split-alerts");
    let output = al(&["graph", "--json", root]);
    assert!(output.status.success(), "{:?}", output);
    let project: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(project["schema"], 1);
    let graphs = project["graphs"].as_array().unwrap();
    assert!(
        graphs
            .iter()
            .any(|graph| graph["target"] == "alerts::count_high")
    );
    assert!(
        graphs
            .iter()
            .any(|graph| graph["target"] == "filters::high")
    );
    assert!(graphs.iter().any(|graph| graph["target"] == "alerts::run"));
    assert!(
        graphs
            .iter()
            .any(|graph| graph["target"] == "alerts::count_high"
                && graph["nodes"][0]["callbacks"][0] == "filters::high")
    );
}

#[test]
fn project_graph_includes_external_interfaces() {
    let source = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/v0.1/examples/alerts.al"
    );
    let output = al(&["graph", "--json", source]);
    assert!(output.status.success(), "{:?}", output);
    let project: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let interfaces = project["externals"].as_array().unwrap();
    assert!(
        interfaces
            .iter()
            .any(|item| item["target"] == "alerts::load" && item["effects"][0] == "read(samples)")
    );
    assert!(
        interfaces.iter().any(
            |item| item["target"] == "alerts::save" && item["returns"] == "Result<Unit, Fault>"
        )
    );
}

#[test]
fn check_failure_is_nonzero_and_reports_path_and_line() {
    let temp = tempfile::tempdir().unwrap();
    std::fs::create_dir(temp.path().join("src")).unwrap();
    std::fs::write(
        temp.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.1\"\nsources = [\"src\"]\n",
    )
    .unwrap();
    std::fs::write(temp.path().join("src/a.al"), "agentlang 0.1;\nmodule a;\nfn run() -> Bool !pure { @ok: Bool = core::not(1u64); return @ok; }\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_al"))
        .args(["check", temp.path().to_str().unwrap()])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("src/a.al:"), "{stderr}");
}

#[test]
fn patch_dry_run_reports_neighborhood_without_rewriting() {
    let project = tempfile::tempdir().unwrap();
    std::fs::create_dir(project.path().join("src")).unwrap();
    std::fs::write(
        project.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.1\"\nsources = [\"src\"]\n",
    )
    .unwrap();
    std::fs::write(
        project.path().join("src/filters.al"),
        "agentlang 0.1;\nmodule filters;\nfn high(value: U64) -> Bool !pure { return true; }\nfn high_priority(value: U64) -> Bool !pure { return true; }\n",
    )
    .unwrap();
    std::fs::write(
        project.path().join("src/alerts.al"),
        "agentlang 0.1;\nmodule alerts;\nfn count(value: U64) -> Bool !pure { @result: Bool = filters::high(value); return @result; }\n",
    )
    .unwrap();
    let alerts_path = project.path().join("src/alerts.al");
    let before = std::fs::read_to_string(&alerts_path).unwrap();
    let base_revision = al_core::project_snapshot(&al_core::load_project(project.path()).unwrap())
        .unwrap()
        .revision;
    let output = al(&[
        "patch",
        "--dry-run",
        "--json",
        "--base-revision",
        &base_revision,
        "--old",
        "filters::high",
        "--new",
        "filters::high_priority",
        project.path().to_str().unwrap(),
    ]);
    assert!(output.status.success(), "{:?}", output);
    let response: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(response["schema"], 1);
    assert_eq!(response["valid"], true);
    assert_eq!(response["candidate_valid"], true);
    assert_eq!(response["affected_domains"][0], "compute");
    assert!(
        response["changes"]["implementation"]["modules"]
            .as_array()
            .unwrap()
            .contains(&serde_json::json!("alerts"))
    );
    assert_eq!(
        response["changes"]["contracts"]["target"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    assert_ne!(
        response["base_revisions"]["alerts"],
        response["candidate_revisions"]["alerts"]
    );
    assert_eq!(
        response["base_revisions"]["filters"],
        response["candidate_revisions"]["filters"]
    );
    assert!(
        !response["changes"]["implementation"]["references"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(std::fs::read_to_string(alerts_path).unwrap(), before);
}

#[test]
fn revisions_reports_current_semantic_revision_for_each_module() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/split-alerts");
    let output = al(&["revisions", "--json", root]);
    assert!(output.status.success(), "{:?}", output);
    let response: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(response["schema"], 1);
    let project = al_core::load_project(std::path::Path::new(root)).unwrap();
    assert_eq!(
        response["revisions"]["alerts"].as_str().unwrap(),
        al_core::project_semantic_revision(&project, "alerts").unwrap()
    );
    assert_eq!(
        response["revisions"]["filters"].as_str().unwrap(),
        al_core::project_semantic_revision(&project, "filters").unwrap()
    );
}

#[test]
fn check_json_includes_structured_diagnostic_fields() {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("a.al");
    std::fs::write(
        &source,
        "agentlang 0.1;\nmodule a;\nfn run() -> Unit !pure { @value: Unit = missing(); return unit; }\n",
    )
    .unwrap();
    let output = al(&["check", "--json", source.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(1));
    let response: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(response["diagnostic"]["reason_code"], "AL2001");
    assert_eq!(response["diagnostic"]["symbol_path"], "missing");
    assert_eq!(response["diagnostic"]["primary"]["span"]["line_start"], 3);
}
