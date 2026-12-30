use std::process::Command;

fn run_al(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_al"))
        .args(args)
        .output()
        .unwrap()
}

fn project_with_replacement(replacement: &str) -> tempfile::TempDir {
    let project = tempfile::tempdir().unwrap();
    std::fs::create_dir(project.path().join("src")).unwrap();
    std::fs::write(
        project.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.1\"\nsources = [\"src\"]\n",
    )
    .unwrap();
    std::fs::write(
        project.path().join("src/filters.al"),
        format!(
            "agentlang 0.1;\nmodule filters;\nfn high(value: U64) -> Bool !pure {{ return true; }}\n{replacement}\n"
        ),
    )
    .unwrap();
    std::fs::write(
        project.path().join("src/alerts.al"),
        "agentlang 0.1;\nmodule alerts;\nfn count(value: U64) -> Bool !pure { @result: Bool = filters::high(value); return @result; }\n",
    )
    .unwrap();
    project
}

#[test]
fn staged_candidate_publishes_only_after_validation() {
    let project =
        project_with_replacement("fn high_priority(value: U64) -> Bool !pure { return true; }");
    let alerts_path = project.path().join("src/alerts.al");
    let filters_path = project.path().join("src/filters.al");
    let original = std::fs::read_to_string(&alerts_path).unwrap();
    let original_filters = std::fs::read_to_string(&filters_path).unwrap();
    let staged = run_al(&[
        "patch",
        "--stage",
        "--json",
        "--old",
        "filters::high",
        "--new",
        "filters::high_priority",
        project.path().to_str().unwrap(),
    ]);

    assert!(staged.status.success(), "{:?}", staged);
    let stage: serde_json::Value = serde_json::from_slice(&staged.stdout).unwrap();
    let stage_id = stage["stage_id"].as_str().unwrap();
    assert_eq!(stage["protected_changes"], serde_json::json!([]));
    assert_eq!(std::fs::read_to_string(&alerts_path).unwrap(), original);
    assert_eq!(
        std::fs::read_to_string(&filters_path).unwrap(),
        original_filters
    );

    let published = run_al(&[
        "patch",
        "--publish",
        stage_id,
        "--json",
        project.path().to_str().unwrap(),
    ]);

    assert!(published.status.success(), "{:?}", published);
    let updated = std::fs::read_to_string(alerts_path).unwrap();
    assert!(updated.contains("filters::high_priority"));
    assert!(!updated.contains("filters::high(value)"));
    assert_eq!(
        std::fs::read_to_string(filters_path).unwrap(),
        original_filters
    );
}

#[test]
fn publish_rejects_a_staged_patch_when_the_base_changed() {
    let project =
        project_with_replacement("fn high_priority(value: U64) -> Bool !pure { return true; }");
    let staged = run_al(&[
        "patch",
        "--stage",
        "--json",
        "--old",
        "filters::high",
        "--new",
        "filters::high_priority",
        project.path().to_str().unwrap(),
    ]);
    assert!(staged.status.success(), "{:?}", staged);
    let stage: serde_json::Value = serde_json::from_slice(&staged.stdout).unwrap();
    let stage_id = stage["stage_id"].as_str().unwrap();
    let alerts_path = project.path().join("src/alerts.al");
    let original = std::fs::read_to_string(&alerts_path).unwrap();
    std::fs::write(
        &alerts_path,
        format!("{original}\n// changed after staging\n"),
    )
    .unwrap();

    let published = run_al(&[
        "patch",
        "--publish",
        stage_id,
        "--json",
        project.path().to_str().unwrap(),
    ]);

    assert_eq!(published.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&published.stdout).contains("stale staged base"));
    assert!(
        std::fs::read_to_string(alerts_path)
            .unwrap()
            .contains("changed after staging")
    );
}

#[test]
fn publish_rechecks_the_staged_candidate_before_touching_sources() {
    let project =
        project_with_replacement("fn high_priority(value: U64) -> Bool !pure { return true; }");
    let staged = run_al(&[
        "patch",
        "--stage",
        "--json",
        "--old",
        "filters::high",
        "--new",
        "filters::high_priority",
        project.path().to_str().unwrap(),
    ]);
    assert!(staged.status.success(), "{:?}", staged);
    let response: serde_json::Value = serde_json::from_slice(&staged.stdout).unwrap();
    let stage_id = response["stage_id"].as_str().unwrap();
    let manifest_path = project
        .path()
        .join(".agentlang/stages")
        .join(stage_id)
        .join("manifest.json");
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&manifest_path).unwrap()).unwrap();
    manifest["files"][0]["after"] = serde_json::Value::String(
        manifest["files"][0]["after"]
            .as_str()
            .unwrap()
            .replace("filters::high_priority", "filters::missing"),
    );
    std::fs::write(&manifest_path, serde_json::to_vec(&manifest).unwrap()).unwrap();
    let alerts_path = project.path().join("src/alerts.al");
    let original = std::fs::read_to_string(&alerts_path).unwrap();

    let published = run_al(&[
        "patch",
        "--publish",
        stage_id,
        "--json",
        project.path().to_str().unwrap(),
    ]);

    assert_eq!(published.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&published.stdout).contains("candidate validation failed"));
    assert_eq!(std::fs::read_to_string(alerts_path).unwrap(), original);
}

#[test]
fn staged_rename_publishes_all_changed_caller_files() {
    let project =
        project_with_replacement("fn high_priority(value: U64) -> Bool !pure { return true; }");
    let second_caller = project.path().join("src/other.al");
    std::fs::write(
        &second_caller,
        "agentlang 0.1;\nmodule other;\nfn check(value: U64) -> Bool !pure { @answer: Bool = filters::high(value); return @answer; }\n",
    )
    .unwrap();
    let staged = run_al(&[
        "patch",
        "--stage",
        "--json",
        "--old",
        "filters::high",
        "--new",
        "filters::high_priority",
        project.path().to_str().unwrap(),
    ]);
    assert!(staged.status.success(), "{:?}", staged);
    let response: serde_json::Value = serde_json::from_slice(&staged.stdout).unwrap();
    let stage_id = response["stage_id"].as_str().unwrap();
    let manifest_path = project
        .path()
        .join(".agentlang/stages")
        .join(stage_id)
        .join("manifest.json");
    let manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(manifest_path).unwrap()).unwrap();
    assert_eq!(manifest["files"].as_array().unwrap().len(), 2);
    assert!(
        std::fs::read_to_string(&second_caller)
            .unwrap()
            .contains("filters::high(value)")
    );

    let published = run_al(&[
        "patch",
        "--publish",
        stage_id,
        project.path().to_str().unwrap(),
    ]);

    assert!(published.status.success(), "{:?}", published);
    assert!(
        std::fs::read_to_string(second_caller)
            .unwrap()
            .contains("filters::high_priority(value)")
    );
}

#[test]
fn persisted_candidate_preserves_empty_declared_source_roots() {
    let project =
        project_with_replacement("fn high_priority(value: U64) -> Bool !pure { return true; }");
    std::fs::write(
        project.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.1\"\nsources = [\"src\", \"empty\"]\n",
    )
    .unwrap();
    std::fs::create_dir(project.path().join("empty")).unwrap();
    let staged = run_al(&[
        "patch",
        "--stage",
        "--json",
        "--old",
        "filters::high",
        "--new",
        "filters::high_priority",
        project.path().to_str().unwrap(),
    ]);
    assert!(staged.status.success(), "{:?}", staged);
    let response: serde_json::Value = serde_json::from_slice(&staged.stdout).unwrap();

    let published = run_al(&[
        "patch",
        "--publish",
        response["stage_id"].as_str().unwrap(),
        project.path().to_str().unwrap(),
    ]);

    assert!(published.status.success(), "{:?}", published);
}

#[test]
fn dry_run_rejects_unresolved_replacement_without_writing_sources() {
    let project = project_with_replacement("");
    let alerts_path = project.path().join("src/alerts.al");
    let original = std::fs::read_to_string(&alerts_path).unwrap();

    let output = run_al(&[
        "patch",
        "--dry-run",
        "--json",
        "--old",
        "filters::high",
        "--new",
        "filters::missing",
        project.path().to_str().unwrap(),
    ]);

    assert_eq!(output.status.code(), Some(1));
    let response: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(response["valid"], false);
    assert!(
        response["error"]
            .as_str()
            .unwrap()
            .contains("filters::missing")
    );
    assert_eq!(std::fs::read_to_string(alerts_path).unwrap(), original);
}

#[test]
fn dry_run_rejects_incompatible_replacement_signature() {
    let project =
        project_with_replacement("fn high_priority(value: Text) -> Bool !pure { return true; }");
    let output = run_al(&[
        "patch",
        "--dry-run",
        "--json",
        "--old",
        "filters::high",
        "--new",
        "filters::high_priority",
        project.path().to_str().unwrap(),
    ]);

    assert_eq!(output.status.code(), Some(1));
    let response: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(response["valid"], false);
    assert!(
        response["error"]
            .as_str()
            .unwrap()
            .contains("incompatible callable signature")
    );
}

#[test]
fn dry_run_rejects_stale_base_snapshot_before_staging() {
    let project = project_with_replacement("");
    let alerts_path = project.path().join("src/alerts.al");
    let original = std::fs::read_to_string(&alerts_path).unwrap();
    let output = run_al(&[
        "patch",
        "--dry-run",
        "--json",
        "--base-revision",
        "fnv1a64:0000000000000000",
        "--old",
        "filters::high",
        "--new",
        "filters::missing",
        project.path().to_str().unwrap(),
    ]);

    assert_eq!(output.status.code(), Some(1));
    let response: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(response["candidate_valid"], false);
    assert!(
        response["error"]
            .as_str()
            .unwrap()
            .contains("stale base snapshot")
    );
    assert_eq!(std::fs::read_to_string(alerts_path).unwrap(), original);
}

#[test]
fn dry_run_rejects_changed_contracts() {
    let project = project_with_replacement(
        "fn high_priority(value: U64) -> Bool !pure\n    ensures core::eq(result, false);\n{ return true; }",
    );
    let output = run_al(&[
        "patch",
        "--dry-run",
        "--json",
        "--old",
        "filters::high",
        "--new",
        "filters::high_priority",
        project.path().to_str().unwrap(),
    ]);

    assert_eq!(output.status.code(), Some(1));
    let response: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(response["candidate_valid"], false);
    assert!(
        response["error"]
            .as_str()
            .unwrap()
            .contains("incompatible contracts")
    );
}

#[test]
fn dry_run_reports_stale_human_notes_without_rewriting_them() {
    let project =
        project_with_replacement("fn high_priority(value: U64) -> Bool !pure { return true; }");
    let loaded = al_core::load_project(project.path()).unwrap();
    let revision = al_core::project_semantic_revision(&loaded, "alerts").unwrap();
    let sidecar = format!(
        "version = 1\nmodule = \"alerts\"\n\n[[note]]\ntarget = \"module\"\nlocale = \"en\"\nauthor = \"test\"\ntitle = \"Alerts\"\nwhy = \"Tracks the module\"\nrevision = \"{revision}\"\n"
    );
    let notes_path = project.path().join("src/alerts.hum");
    std::fs::write(&notes_path, &sidecar).unwrap();

    let output = run_al(&[
        "patch",
        "--dry-run",
        "--json",
        "--old",
        "filters::high",
        "--new",
        "filters::high_priority",
        project.path().to_str().unwrap(),
    ]);

    assert!(output.status.success(), "{:?}", output);
    let response: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let warnings = response["changes"]["notes"]["warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0], "stale revision alerts:module");
    assert_eq!(std::fs::read_to_string(notes_path).unwrap(), sidecar);
}

fn write_current_alert_note(project: &tempfile::TempDir) {
    let loaded = al_core::load_project(project.path()).unwrap();
    let revision = al_core::project_semantic_revision(&loaded, "alerts").unwrap();
    let sidecar = format!(
        r#"version = 1
module = "alerts"

[[note]]
target = "module"
locale = "en"
author = "test"
title = "Alerts"
why = "Tracks the module"
revision = "{revision}"
"#
    );
    std::fs::write(project.path().join("src/alerts.hum"), sidecar).unwrap();
}

fn stage_reference_rename(project: &tempfile::TempDir) -> serde_json::Value {
    let output = run_al(&[
        "patch",
        "--stage",
        "--json",
        "--old",
        "filters::high",
        "--new",
        "filters::high_priority",
        project.path().to_str().unwrap(),
    ]);
    assert!(output.status.success(), "{:?}", output);
    serde_json::from_slice(&output.stdout).unwrap()
}

fn assert_manifest_has_protected_notes(project: &tempfile::TempDir, stage_id: &str) {
    let manifest_path = project
        .path()
        .join(".agentlang/stages")
        .join(stage_id)
        .join("manifest.json");
    let manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(manifest_path).unwrap()).unwrap();
    assert_eq!(manifest["protected_changes"], serde_json::json!(["notes"]));
}

fn publish_rejecting_protected_changes(project: &tempfile::TempDir, stage_id: &str) {
    let output = run_al(&[
        "patch",
        "--publish",
        stage_id,
        "--json",
        project.path().to_str().unwrap(),
    ]);
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stdout).contains("--allow-protected"));
}

fn publish_allowing_protected_changes(project: &tempfile::TempDir, stage_id: &str) {
    let output = run_al(&[
        "patch",
        "--publish",
        stage_id,
        "--allow-protected",
        project.path().to_str().unwrap(),
    ]);
    assert!(output.status.success(), "{:?}", output);
}

#[test]
fn staged_note_changes_require_explicit_protected_permission() {
    let project =
        project_with_replacement("fn high_priority(value: U64) -> Bool !pure { return true; }");
    write_current_alert_note(&project);
    let stage = stage_reference_rename(&project);
    assert_eq!(stage["protected_changes"], serde_json::json!(["notes"]));
    let stage_id = stage["stage_id"].as_str().unwrap();
    assert_manifest_has_protected_notes(&project, stage_id);
    publish_rejecting_protected_changes(&project, stage_id);
    publish_allowing_protected_changes(&project, stage_id);
}

#[test]
fn malformed_human_notes_are_reported_without_invalidating_graph_candidate() {
    let project =
        project_with_replacement("fn high_priority(value: U64) -> Bool !pure { return true; }");
    let notes_path = project.path().join("src/alerts.hum");
    std::fs::write(&notes_path, "version = [bad toml").unwrap();

    let output = run_al(&[
        "patch",
        "--dry-run",
        "--json",
        "--old",
        "filters::high",
        "--new",
        "filters::high_priority",
        project.path().to_str().unwrap(),
    ]);

    assert!(output.status.success(), "{:?}", output);
    let response: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(response["candidate_valid"], true);
    assert_eq!(response["valid"], true);
    assert!(
        response["changes"]["notes"]["error"]
            .as_str()
            .unwrap()
            .contains("invalid note")
    );
    assert_eq!(
        std::fs::read_to_string(notes_path).unwrap(),
        "version = [bad toml"
    );
}

#[test]
fn patch_parser_rejects_conflicting_operations_before_loading_project() {
    let output = run_al(&[
        "patch",
        "--stage",
        "--dry-run",
        "--old",
        "old::symbol",
        "--new",
        "new::symbol",
    ]);

    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("one operation at a time"));
}

#[test]
fn patch_parser_requires_option_values() {
    let output = run_al(&["patch", "--publish"]);

    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("unknown option \"--publish\""));
}

fn write_source_edits(project: &tempfile::TempDir, edits: serde_json::Value) -> std::path::PathBuf {
    let path = project.path().join("candidate-edits.json");
    let document = serde_json::json!({"schema": 1, "edits": edits});
    std::fs::write(&path, document.to_string()).unwrap();
    path
}

fn run_source_edit_json(
    project: &tempfile::TempDir,
    mode: &str,
    edits: serde_json::Value,
) -> std::process::Output {
    let path = write_source_edits(project, edits);
    run_al(&[
        "patch",
        mode,
        "--json",
        "--edits",
        path.to_str().unwrap(),
        project.path().to_str().unwrap(),
    ])
}

fn stage_source_edits_json(project: &tempfile::TempDir, edits: serde_json::Value) -> String {
    let output = run_source_edit_json(project, "--stage", edits);
    assert!(output.status.success(), "{:?}", output);
    serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()["stage_id"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn publish_source_stage(
    project: &tempfile::TempDir,
    stage_id: &str,
    extra_options: &[&str],
) -> std::process::Output {
    let mut arguments = vec!["patch", "--publish", stage_id];
    arguments.extend_from_slice(extra_options);
    arguments.push("--json");
    arguments.push(project.path().to_str().unwrap());
    run_al(&arguments)
}

fn source_pair(project: &tempfile::TempDir) -> (String, String) {
    let filters = std::fs::read_to_string(project.path().join("src/filters.al")).unwrap();
    let alerts = std::fs::read_to_string(project.path().join("src/alerts.al")).unwrap();
    (filters, alerts)
}

#[test]
fn source_edit_dry_run_reports_candidate_without_mutating_sources() {
    let project = project_with_replacement("");
    let before = source_pair(&project);
    let output = run_source_edit_json(
        &project,
        "--dry-run",
        serde_json::json!([
            {"path":"src/filters.al","old":"return true;","new":"return false;"}
        ]),
    );
    assert!(output.status.success(), "{:?}", output);
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["stage_id"], serde_json::Value::Null);
    assert_eq!(source_pair(&project), before);
}

#[test]
fn source_edit_rejects_paths_with_parent_traversal() {
    let project = project_with_replacement("");
    let output = run_source_edit_json(
        &project,
        "--dry-run",
        serde_json::json!([
            {"path":"../outside.al","old":"return true;","new":"return false;"}
        ]),
    );
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("safe relative .al"));
}

#[test]
fn source_edit_rejects_invalid_candidate_without_mutating_sources() {
    let project = project_with_replacement("");
    let before = source_pair(&project);
    let output = run_source_edit_json(
        &project,
        "--dry-run",
        serde_json::json!([
            {"path":"src/filters.al","old":"return true;","new":"return ("}
        ]),
    );
    assert!(!output.status.success());
    assert_eq!(source_pair(&project), before);
}

#[test]
fn source_edit_rejects_a_stale_base_revision() {
    let project = project_with_replacement("");
    let edits = write_source_edits(
        &project,
        serde_json::json!([
            {"path":"src/filters.al","old":"return true;","new":"return false;"}
        ]),
    );
    let output = run_al(&[
        "patch",
        "--dry-run",
        "--json",
        "--base-revision",
        "stale",
        "--edits",
        edits.to_str().unwrap(),
        project.path().to_str().unwrap(),
    ]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("stale base snapshot"));
}

#[test]
fn source_edit_rejects_ambiguous_old_text() {
    let project = project_with_replacement("fn duplicate() -> Bool !pure { return true; }");
    let output = run_source_edit_json(
        &project,
        "--dry-run",
        serde_json::json!([
            {"path":"src/filters.al","old":"return true;","new":"return false;"}
        ]),
    );
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("ambiguous"));
}

#[test]
fn staged_source_edits_require_protected_permission_for_multi_file_candidate() {
    let project = project_with_replacement("");
    let before = source_pair(&project);
    let stage_id = stage_source_edits_json(
        &project,
        serde_json::json!([
            {"path":"src/filters.al","old":"return true;","new":"return false;"},
            {"path":"src/alerts.al","old":"return @result;","new":"return core::not(@result);"}
        ]),
    );
    let denied = publish_source_stage(&project, &stage_id, &[]);
    assert!(!denied.status.success());
    assert_eq!(source_pair(&project), before);
    let allowed = publish_source_stage(&project, &stage_id, &["--allow-protected"]);
    assert!(allowed.status.success(), "{:?}", allowed);
    let published = source_pair(&project);
    assert!(published.0.contains("return false;"));
    assert!(published.1.contains("return core::not(@result);"));
}

#[test]
fn staged_arbitrary_source_edit_validates_and_publishes_only_after_approval() {
    let project = project_with_replacement("");
    let before = source_pair(&project);
    let stage_id = stage_source_edits_json(
        &project,
        serde_json::json!([
            {"path":"src/filters.al","old":"return true;","new":"return false;"}
        ]),
    );
    assert_eq!(source_pair(&project), before);
    let published = publish_source_stage(&project, &stage_id, &[]);
    assert!(published.status.success(), "{:?}", published);
    let after = source_pair(&project);
    assert!(after.0.contains("return false;"));
    assert_eq!(after.1, before.1);
}
