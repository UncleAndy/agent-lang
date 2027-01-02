use sha2::Digest;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Output, Stdio};

struct RunningViewer(Child);

impl Drop for RunningViewer {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn al(args: &[&str]) -> Output {
    al_with_env(args, &[])
}

fn al_with_env(args: &[&str], environment: &[(&str, &str)]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_al"));
    command.args(args);
    for (key, value) in environment {
        command.env(key, value);
    }
    command.output().unwrap()
}
#[test]
fn interface() {
    let help = al(&["--help"]);
    assert!(help.status.success());
    let help_text = String::from_utf8(help.stdout).unwrap();
    assert!(help_text.contains("check"));
    assert!(help_text.contains("compile PATH MODULE::FUNCTION"));
    assert!(help_text.contains("--output DIR"));
    assert!(help_text.contains("--locked"));
    assert!(help_text.contains("--graph-provider EXTERNAL=FUNCTION"));
    assert!(help_text.contains("--deployment-policy PATH"));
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
fn compile_builds_generated_rust_in_debug_and_release() {
    let temp = tempfile::tempdir().unwrap();
    std::fs::create_dir(temp.path().join("src")).unwrap();
    std::fs::write(
        temp.path().join("AgentLang.toml"),
        r#"[project]
language = "0.1"
sources = ["src"]
"#,
    )
    .unwrap();
    std::fs::write(
        temp.path().join("src/app.al"),
        r#"agentlang 0.1;
module app;
fn run(value: U64) -> U64 !pure {
    @next: U64 = core::add(value, 1u64);
    return @next;
}
"#,
    )
    .unwrap();

    for (profile, release_flag) in [("debug", None), ("release", Some("--release"))] {
        let output_dir = temp.path().join(format!("generated-{profile}"));
        let mut args = vec![
            "compile",
            temp.path().to_str().unwrap(),
            "app::run",
            "--output",
        ];
        args.push(output_dir.to_str().unwrap());
        if let Some(flag) = release_flag {
            args.push(flag);
        }
        args.push("--json");
        let output = al(&args);
        assert!(
            output.status.success(),
            "compile {profile} failed:\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let response: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(response["ok"], true);
        assert_eq!(response["profile"], profile);
        assert_eq!(response["entry"], "app::run");
        assert!(output_dir.join("Cargo.toml").is_file());
        assert!(output_dir.join("src/lib.rs").is_file());
        assert!(output_dir.join("agentlang-source-map.json").is_file());
        let target_profile = if profile == "release" {
            "release"
        } else {
            "debug"
        };
        assert!(
            output_dir
                .join("target")
                .join(target_profile)
                .join("deps")
                .is_dir()
        );
    }
}

#[test]
fn compile_accepts_explicit_agentlang_graph_provider_bindings() {
    let temp = tempfile::tempdir().unwrap();
    let source =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/v0.1/examples/peak.al");
    for (profile, release_flag) in [("debug", None), ("release", Some("--release"))] {
        let output_dir = temp.path().join(format!("generated-{profile}"));
        let mut arguments = vec![
            "compile",
            source.to_str().unwrap(),
            "peak::maximum",
            "--graph-provider",
            "peak::larger=peak::local_larger",
            "--output",
        ];
        arguments.push(output_dir.to_str().unwrap());
        if let Some(flag) = release_flag {
            arguments.push(flag);
        }
        arguments.push("--json");
        let output = al(&arguments);
        assert!(
            output.status.success(),
            "provider-bound {profile} compile failed:\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let response: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(response["ok"], true);
        assert_eq!(response["profile"], profile);
        assert!(output_dir.join("src/lib.rs").is_file());
    }
    let malformed = al(&[
        "compile",
        source.to_str().unwrap(),
        "peak::maximum",
        "--graph-provider",
        "invalid",
    ]);
    assert_eq!(malformed.status.code(), Some(2));
    let duplicate = al(&[
        "compile",
        source.to_str().unwrap(),
        "peak::maximum",
        "--graph-provider",
        "peak::larger=peak::local_larger",
        "--graph-provider",
        "peak::larger=peak::maximum",
    ]);
    assert_eq!(duplicate.status.code(), Some(2));
    assert!(
        String::from_utf8(duplicate.stderr)
            .unwrap()
            .contains("duplicate")
    );
    let incompatible = al(&[
        "compile",
        source.to_str().unwrap(),
        "peak::maximum",
        "--graph-provider",
        "peak::larger=peak::maximum",
        "--json",
    ]);
    assert_eq!(incompatible.status.code(), Some(1));
    let report: serde_json::Value = serde_json::from_slice(&incompatible.stdout).unwrap();
    assert_eq!(report["stage"], "provider-resolution");
}

fn read_json(path: &std::path::Path) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn compile_native_cli_profile(
    source: &std::path::Path,
    output_dir: &std::path::Path,
    profile: &str,
) -> serde_json::Value {
    let mut arguments = vec![
        "compile",
        source.to_str().unwrap(),
        "peak::maximum",
        "--native-provider",
        "peak::larger=agentlang.rust.u64-maximum@1",
        "--output",
        output_dir.to_str().unwrap(),
    ];
    if profile == "release" {
        arguments.push("--release");
    }
    arguments.push("--json");
    let output = al(&arguments);
    assert!(
        output.status.success(),
        "native provider {profile} compile failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn file_sha256(path: &std::path::Path) -> String {
    let hash = sha2::Sha256::digest(std::fs::read(path).unwrap());
    format!(
        "sha256:{}",
        hash.iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    )
}

fn assert_file_sha256(actual: &serde_json::Value, path: &std::path::Path) {
    let expected = file_sha256(path);
    assert_eq!(
        actual.as_str(),
        Some(expected.as_str()),
        "file hash for {}",
        path.display()
    );
}

fn assert_build_provenance(
    provenance: &serde_json::Value,
    output_dir: &std::path::Path,
    profile: &str,
) {
    assert_eq!(provenance["schema"], 1);
    assert_eq!(provenance["implementation"]["package"], "al-cli");
    assert!(
        provenance["toolchain"]["cargo"]
            .as_str()
            .unwrap()
            .contains("cargo")
    );
    assert!(
        provenance["toolchain"]["rustc"]
            .as_str()
            .unwrap()
            .contains("rustc")
    );
    assert_file_sha256(
        &provenance["toolchain"]["cargo_sha256"],
        std::path::Path::new(
            provenance["toolchain"]["cargo_executable"]
                .as_str()
                .unwrap(),
        ),
    );
    assert_file_sha256(
        &provenance["toolchain"]["rustc_sha256"],
        std::path::Path::new(
            provenance["toolchain"]["rustc_executable"]
                .as_str()
                .unwrap(),
        ),
    );
    for input in [
        "Cargo.toml",
        "Cargo.lock",
        "src/lib.rs",
        "agentlang-abi-v1.h",
        "agentlang-abi-v2.h",
    ] {
        assert_file_sha256(&provenance["inputs"][input], &output_dir.join(input));
    }
    assert_file_sha256(
        &provenance["implementation"]["executable_sha256"],
        std::path::Path::new(env!("CARGO_BIN_EXE_al")),
    );
    assert_file_sha256(
        &provenance["selection_artifact_sha256"],
        &output_dir.join("agentlang-native-providers.json"),
    );
    let command = provenance["build"]["command"].as_array().unwrap();
    assert_eq!(command[0], "build");
    assert_eq!(command[1], "--offline");
    assert_eq!(command[2], "--locked");
    assert_eq!(
        command.last().unwrap(),
        if profile == "release" {
            "--release"
        } else {
            "Cargo.toml"
        }
    );
}

fn assert_native_cli_artifacts(
    output_dir: &std::path::Path,
    response: &serde_json::Value,
    profile: &str,
) {
    assert_eq!(response["ok"], true);
    assert_eq!(response["profile"], profile);
    let abi_header = std::fs::read_to_string(output_dir.join("agentlang-abi-v1.h")).unwrap();
    assert!(abi_header.contains("agentlang_entrypoint_v1"));
    assert!(abi_header.contains("AGENTLANG_ABI_V1_PANIC 3"));
    let abi_v2_header = std::fs::read_to_string(output_dir.join("agentlang-abi-v2.h")).unwrap();
    assert!(abi_v2_header.contains("agentlang_entrypoint_v2"));
    assert!(abi_v2_header.contains("AGENTLANG_ABI_V2_HOST_OUTCOME_UNKNOWN 5"));
    assert!(abi_v2_header.contains("AGENTLANG_HOST_CALLBACK_OK 0"));
    assert!(abi_v2_header.contains("AGENTLANG_HOST_CALLBACK_UNAVAILABLE 1"));
    assert!(abi_v2_header.contains("AGENTLANG_HOST_CALLBACK_OUTCOME_UNKNOWN 2"));
    assert!(
        std::fs::read_to_string(output_dir.join("src/lib.rs"))
            .unwrap()
            .contains("::std::cmp::max")
    );
    let provider_path = output_dir.join("agentlang-native-providers.json");
    let providers = read_json(&provider_path);
    assert_eq!(
        providers["entries"][0]["provider_id"],
        "agentlang.rust.u64-maximum@1"
    );
    assert_eq!(
        response["native_providers"],
        provider_path.to_str().unwrap()
    );
    let lock = read_json(&output_dir.join("agentlang-build-lock.json"));
    assert_eq!(lock["profile"], profile);
    assert_eq!(lock["semantic_build_key"], response["semantic_build_key"]);
    assert_eq!(
        lock["native_providers"][0]["provider_id"],
        "agentlang.rust.u64-maximum@1"
    );
    assert_build_provenance(&lock["provenance"], output_dir, profile);
}

#[test]
fn compile_accepts_only_the_catalog_native_provider_and_records_its_selection() {
    let temp = tempfile::tempdir().unwrap();
    let source =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/v0.1/examples/peak.al");
    for profile in ["debug", "release"] {
        let output_dir = temp.path().join(format!("native-{profile}"));
        let response = compile_native_cli_profile(&source, &output_dir, profile);
        assert_native_cli_artifacts(&output_dir, &response, profile);
    }
    let unknown = al(&[
        "compile",
        source.to_str().unwrap(),
        "peak::maximum",
        "--native-provider",
        "peak::larger=/tmp/provider.rs",
    ]);
    assert_eq!(unknown.status.code(), Some(2));
}

#[test]
fn locked_compile_requires_and_preserves_the_exact_build_selection() {
    let temp = tempfile::tempdir().unwrap();
    let published_source =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/v0.1/examples/peak.al");
    let source = temp.path().join("peak.al");
    std::fs::copy(&published_source, &source).unwrap();
    let output_dir = temp.path().join("locked-peak");
    let missing = al(&[
        "compile",
        source.to_str().unwrap(),
        "peak::maximum",
        "--native-provider",
        "peak::larger=agentlang.rust.u64-maximum@1",
        "--locked",
        "--output",
        output_dir.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(missing.status.code(), Some(1));
    let missing_report: serde_json::Value = serde_json::from_slice(&missing.stdout).unwrap();
    assert_eq!(missing_report["stage"], "build-lock");
    assert!(!output_dir.exists());

    compile_native_cli_profile(&source, &output_dir, "debug");
    std::fs::write(
        temp.path().join("peak.hum"),
        "version = 1\nmodule = \"peak\"\n",
    )
    .unwrap();
    let lock_path = output_dir.join("agentlang-build-lock.json");
    let exact_lock = std::fs::read(&lock_path).unwrap();
    let matching = al(&[
        "compile",
        source.to_str().unwrap(),
        "peak::maximum",
        "--native-provider",
        "peak::larger=agentlang.rust.u64-maximum@1",
        "--output",
        output_dir.to_str().unwrap(),
        "--locked",
        "--json",
    ]);
    assert!(
        matching.status.success(),
        "matching locked compile failed:\n{}\n{}",
        String::from_utf8_lossy(&matching.stdout),
        String::from_utf8_lossy(&matching.stderr)
    );
    let lock_after_matching = std::fs::read(&lock_path).unwrap();
    assert_eq!(lock_after_matching, exact_lock);

    let changed_profile = al(&[
        "compile",
        source.to_str().unwrap(),
        "peak::maximum",
        "--native-provider",
        "peak::larger=agentlang.rust.u64-maximum@1",
        "--release",
        "--output",
        output_dir.to_str().unwrap(),
        "--locked",
        "--json",
    ]);
    assert_eq!(changed_profile.status.code(), Some(1));
    let profile_report: serde_json::Value =
        serde_json::from_slice(&changed_profile.stdout).unwrap();
    assert_eq!(profile_report["stage"], "build-lock");
    assert_eq!(std::fs::read(&lock_path).unwrap(), lock_after_matching);

    let mismatched = al(&[
        "compile",
        source.to_str().unwrap(),
        "peak::maximum",
        "--graph-provider",
        "peak::larger=peak::local_larger",
        "--output",
        output_dir.to_str().unwrap(),
        "--locked",
        "--json",
    ]);
    assert_eq!(mismatched.status.code(), Some(1));
    let mismatch_report: serde_json::Value = serde_json::from_slice(&mismatched.stdout).unwrap();
    assert_eq!(mismatch_report["stage"], "build-lock");
    assert_eq!(std::fs::read(&lock_path).unwrap(), lock_after_matching);

    let cargo_lock_path = output_dir.join("Cargo.lock");
    let original_cargo_lock = std::fs::read(&cargo_lock_path).unwrap();
    let mut changed_cargo_lock = original_cargo_lock.clone();
    changed_cargo_lock.extend_from_slice(b"\n# changed after locking\n");
    std::fs::write(&cargo_lock_path, changed_cargo_lock).unwrap();
    let changed_input = al(&[
        "compile",
        source.to_str().unwrap(),
        "peak::maximum",
        "--native-provider",
        "peak::larger=agentlang.rust.u64-maximum@1",
        "--output",
        output_dir.to_str().unwrap(),
        "--locked",
        "--json",
    ]);
    assert_eq!(changed_input.status.code(), Some(1));
    let changed_input_report: serde_json::Value =
        serde_json::from_slice(&changed_input.stdout).unwrap();
    assert_eq!(changed_input_report["stage"], "build-lock");
    assert_eq!(std::fs::read(&lock_path).unwrap(), lock_after_matching);
}

#[test]
fn locked_build_failure_preserves_the_last_successful_build_lock() {
    let temp = tempfile::tempdir().unwrap();
    let published_source =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/v0.1/examples/peak.al");
    let source = temp.path().join("peak.al");
    std::fs::copy(&published_source, &source).unwrap();
    let output_dir = temp.path().join("locked-peak");
    compile_native_cli_profile(&source, &output_dir, "debug");
    let lock_path = output_dir.join("agentlang-build-lock.json");
    let successful_lock = std::fs::read(&lock_path).unwrap();

    let target_dir = output_dir.join("target");
    std::fs::remove_dir_all(&target_dir).unwrap();
    std::fs::write(&target_dir, b"target path is intentionally not a directory").unwrap();
    let failed = al(&[
        "compile",
        source.to_str().unwrap(),
        "peak::maximum",
        "--native-provider",
        "peak::larger=agentlang.rust.u64-maximum@1",
        "--output",
        output_dir.to_str().unwrap(),
        "--locked",
        "--json",
    ]);
    assert!(!failed.status.success());
    assert_eq!(std::fs::read(&lock_path).unwrap(), successful_lock);
}

fn alerts_source_path() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/v0.1/examples/alerts.al")
}

fn write_alerts_policy(path: &std::path::Path, include_extra_grant: bool) {
    let mut grants = vec![
        serde_json::json!({"mode": "read", "resource": "alerts::samples"}),
        serde_json::json!({"mode": "write", "resource": "alerts::summary"}),
    ];
    if include_extra_grant {
        grants.push(serde_json::json!({"mode": "observe", "resource": "alerts::status"}));
    }
    let policy = serde_json::json!({
        "schema": 1,
        "grants": grants,
        "provider_grants": [{
            "provider_id": "agentlang.host.json-callback@2",
            "capability": "host-callback"
        }]
    });
    std::fs::write(path, serde_json::to_vec_pretty(&policy).unwrap()).unwrap();
}

fn alerts_host_command(
    output_dir: &std::path::Path,
    policy: Option<&std::path::Path>,
    locked: bool,
) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_al"));
    command
        .arg("compile")
        .arg(alerts_source_path())
        .args([
            "alerts::run",
            "--native-provider",
            "alerts::load=agentlang.host.json-callback@2",
        ])
        .args([
            "--native-provider",
            "alerts::save=agentlang.host.json-callback@2",
        ]);
    if let Some(policy) = policy {
        command.arg("--deployment-policy").arg(policy);
    }
    command.arg("--output").arg(output_dir);
    if locked {
        command.arg("--locked");
    }
    command.arg("--json");
    command
}

fn assert_effectful_callback_artifacts(output_dir: &std::path::Path) {
    let source_text = std::fs::read_to_string(output_dir.join("src/lib.rs")).unwrap();
    assert!(source_text.contains("agentlang_entrypoint_v2"));
    assert!(source_text.contains("alerts::load"));
    assert!(source_text.contains("alerts::save"));
    let providers = read_json(&output_dir.join("agentlang-native-providers.json"));
    assert_eq!(providers["entries"].as_array().unwrap().len(), 2);
    assert_eq!(
        providers["entries"][0]["provider_id"],
        "agentlang.host.json-callback@2"
    );
}

fn assert_recorded_policy_provenance(output_dir: &std::path::Path) {
    let lock = read_json(&output_dir.join("agentlang-build-lock.json"));
    assert_build_provenance(&lock["provenance"], output_dir, "debug");
    let artifact = output_dir.join("agentlang-deployment-policy.json");
    let policy = read_json(&artifact);
    assert_eq!(policy["schema"], 1);
    assert_eq!(policy["grants"].as_array().unwrap().len(), 2);
    assert_eq!(policy["provider_grants"].as_array().unwrap().len(), 1);
    assert_eq!(
        lock["deployment_policy"]["provider_grants"][0]["capability"],
        "host-callback"
    );
    assert_file_sha256(&lock["deployment_policy"]["sha256"], &artifact);
    assert_file_sha256(
        &lock["provenance"]["inputs"]["agentlang-deployment-policy.json"],
        &artifact,
    );
}

#[test]
fn compile_accepts_effectful_json_host_callbacks_and_records_v2_abi() {
    let temp = tempfile::tempdir().unwrap();
    let policy = temp.path().join("deployment-policy.json");
    write_alerts_policy(&policy, false);
    let output_dir = temp.path().join("alerts-host");
    let output = alerts_host_command(&output_dir, Some(&policy), false)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "effectful native-provider compile failed: {output:?}"
    );
    assert_effectful_callback_artifacts(&output_dir);
    assert_recorded_policy_provenance(&output_dir);
}

#[test]
fn locked_alerts_build_requires_the_same_deployment_policy() {
    let temp = tempfile::tempdir().unwrap();
    let policy = temp.path().join("deployment-policy.json");
    write_alerts_policy(&policy, false);
    let output_dir = temp.path().join("alerts-host");
    assert!(
        alerts_host_command(&output_dir, Some(&policy), false)
            .output()
            .unwrap()
            .status
            .success()
    );
    let lock_path = output_dir.join("agentlang-build-lock.json");
    let successful_lock = std::fs::read(&lock_path).unwrap();
    let matching = alerts_host_command(&output_dir, Some(&policy), true)
        .output()
        .unwrap();
    assert!(
        matching.status.success(),
        "matching locked policy compile failed: {matching:?}"
    );
    assert_eq!(std::fs::read(&lock_path).unwrap(), successful_lock);
    write_alerts_policy(&policy, true);
    let changed = alerts_host_command(&output_dir, Some(&policy), true)
        .output()
        .unwrap();
    assert_eq!(changed.status.code(), Some(1));
    let report: serde_json::Value = serde_json::from_slice(&changed.stdout).unwrap();
    assert_eq!(report["stage"], "build-lock");
    assert_eq!(std::fs::read(&lock_path).unwrap(), successful_lock);
}

#[test]
fn failed_unlocked_policy_build_preserves_successful_policy_metadata() {
    let temp = tempfile::tempdir().unwrap();
    let policy = temp.path().join("deployment-policy.json");
    write_alerts_policy(&policy, false);
    let output_dir = temp.path().join("alerts-host");
    assert!(
        alerts_host_command(&output_dir, Some(&policy), false)
            .output()
            .unwrap()
            .status
            .success()
    );
    let lock_path = output_dir.join("agentlang-build-lock.json");
    let artifact_path = output_dir.join("agentlang-deployment-policy.json");
    let successful_lock = std::fs::read(&lock_path).unwrap();
    let successful_artifact = std::fs::read(&artifact_path).unwrap();
    let mut failed_build = alerts_host_command(&output_dir, Some(&policy), false);
    failed_build.env("RUSTFLAGS", "--not-a-real-rustc-option");
    assert_eq!(failed_build.output().unwrap().status.code(), Some(1));
    assert_eq!(std::fs::read(&lock_path).unwrap(), successful_lock);
    assert_eq!(std::fs::read(&artifact_path).unwrap(), successful_artifact);
}

#[test]
fn metadata_publication_failure_preserves_the_previous_successful_lock() {
    let temp = tempfile::tempdir().unwrap();
    let output_dir = temp.path().join("shared-output");
    let peak_source =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/v0.1/examples/peak.al");
    let baseline = al(&[
        "compile",
        peak_source.to_str().unwrap(),
        "peak::maximum",
        "--native-provider",
        "peak::larger=agentlang.rust.u64-maximum@1",
        "--output",
        output_dir.to_str().unwrap(),
        "--json",
    ]);
    assert!(
        baseline.status.success(),
        "baseline compile failed: {baseline:?}"
    );
    let lock_path = output_dir.join("agentlang-build-lock.json");
    let previous_lock = std::fs::read(&lock_path).unwrap();
    std::fs::create_dir(output_dir.join("agentlang-deployment-policy.json")).unwrap();

    let policy = temp.path().join("deployment-policy.json");
    write_alerts_policy(&policy, false);
    let failed = alerts_host_command(&output_dir, Some(&policy), false)
        .output()
        .unwrap();
    assert_eq!(failed.status.code(), Some(1));
    let report: serde_json::Value = serde_json::from_slice(&failed.stdout).unwrap();
    assert_eq!(report["stage"], "deployment-policy");
    assert_eq!(std::fs::read(&lock_path).unwrap(), previous_lock);
}

#[test]
fn deployment_policy_rejects_an_ungranted_provider_capability() {
    let temp = tempfile::tempdir().unwrap();
    let source =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/v0.1/examples/alerts.al");
    let policy = temp.path().join("deployment-policy.json");
    std::fs::write(
        &policy,
        r#"{"schema":1,"grants":[{"mode":"read","resource":"alerts::samples"},{"mode":"write","resource":"alerts::summary"}],"provider_grants":[]}"#,
    )
    .unwrap();
    let output_dir = temp.path().join("alerts-host");
    let output = al(&[
        "compile",
        source.to_str().unwrap(),
        "alerts::run",
        "--native-provider",
        "alerts::load=agentlang.host.json-callback@2",
        "--native-provider",
        "alerts::save=agentlang.host.json-callback@2",
        "--deployment-policy",
        policy.to_str().unwrap(),
        "--output",
        output_dir.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(output.status.code(), Some(1));
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["stage"], "deployment-policy");
    assert!(report["error"].as_str().unwrap().contains("provider grant"));
    assert!(report["error"].as_str().unwrap().contains("host-callback"));
    assert!(!output_dir.exists());
}

#[test]
fn deployment_policy_rejects_unqualified_resources_before_writing_output() {
    let temp = tempfile::tempdir().unwrap();
    let source =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/v0.1/examples/alerts.al");
    let policy = temp.path().join("deployment-policy.json");
    std::fs::write(
        &policy,
        r#"{"schema":1,"grants":[{"mode":"read","resource":"samples"},{"mode":"write","resource":"alerts::summary"}],"provider_grants":[{"provider_id":"agentlang.host.json-callback@2","capability":"host-callback"}]}"#,
    )
    .unwrap();
    let output_dir = temp.path().join("alerts-host");
    let output = al(&[
        "compile",
        source.to_str().unwrap(),
        "alerts::run",
        "--native-provider",
        "alerts::load=agentlang.host.json-callback@2",
        "--native-provider",
        "alerts::save=agentlang.host.json-callback@2",
        "--deployment-policy",
        policy.to_str().unwrap(),
        "--output",
        output_dir.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(output.status.code(), Some(1));
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["stage"], "deployment-policy");
    assert!(
        report["error"]
            .as_str()
            .unwrap()
            .contains("qualified AgentLang path")
    );
    assert!(!output_dir.exists());
}

#[test]
fn effectful_entry_requires_an_explicit_deployment_policy() {
    let temp = tempfile::tempdir().unwrap();
    let source =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/v0.1/examples/alerts.al");
    let output_dir = temp.path().join("alerts-host");
    let output = al(&[
        "compile",
        source.to_str().unwrap(),
        "alerts::run",
        "--native-provider",
        "alerts::load=agentlang.host.json-callback@2",
        "--native-provider",
        "alerts::save=agentlang.host.json-callback@2",
        "--output",
        output_dir.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(output.status.code(), Some(1));
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["stage"], "deployment-policy");
    assert!(
        report["error"]
            .as_str()
            .unwrap()
            .contains("read(alerts::samples)")
    );
    assert!(
        report["error"]
            .as_str()
            .unwrap()
            .contains("write(alerts::summary)")
    );
    assert!(!output_dir.exists());
}

#[test]
fn effectful_provider_compile_rejects_missing_deployment_grants() {
    let temp = tempfile::tempdir().unwrap();
    let source =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/v0.1/examples/alerts.al");
    let policy = temp.path().join("deployment-policy.json");
    std::fs::write(
        &policy,
        r#"{"schema":1,"grants":[{"mode":"read","resource":"alerts::samples"}],"provider_grants":[{"provider_id":"agentlang.host.json-callback@2","capability":"host-callback"}]}"#,
    )
    .unwrap();
    let output_dir = temp.path().join("alerts-host");
    let output = al(&[
        "compile",
        source.to_str().unwrap(),
        "alerts::run",
        "--native-provider",
        "alerts::load=agentlang.host.json-callback@2",
        "--native-provider",
        "alerts::save=agentlang.host.json-callback@2",
        "--deployment-policy",
        policy.to_str().unwrap(),
        "--output",
        output_dir.to_str().unwrap(),
        "--json",
    ]);

    assert_eq!(output.status.code(), Some(1));
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["stage"], "deployment-policy");
    assert!(report["error"].as_str().unwrap().contains("write"));
    assert!(!output_dir.exists());
}

#[test]
fn compile_uses_embedded_toolchain_when_runtime_rustc_is_overridden() {
    let temp = tempfile::tempdir().unwrap();
    let source =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/v0.1/examples/peak.al");
    let output_dir = temp.path().join("generated");
    let output = Command::new(env!("CARGO_BIN_EXE_al"))
        .args([
            "compile",
            source.to_str().unwrap(),
            "peak::maximum",
            "--native-provider",
            "peak::larger=agentlang.rust.u64-maximum@1",
            "--output",
            output_dir.to_str().unwrap(),
            "--json",
        ])
        .env("RUSTC", temp.path().join("missing-rustc"))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn compile_rejects_stale_lock_without_rewriting_it() {
    let temp = tempfile::tempdir().unwrap();
    let source =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/v0.1/examples/peak.al");
    let output_dir = temp.path().join("generated");
    std::fs::create_dir_all(&output_dir).unwrap();
    let lock_path = output_dir.join("Cargo.lock");
    let original_lock = "version = 4\n";
    std::fs::write(&lock_path, original_lock).unwrap();

    let output = al(&[
        "compile",
        source.to_str().unwrap(),
        "peak::maximum",
        "--output",
        output_dir.to_str().unwrap(),
        "--json",
    ]);
    assert!(!output.status.success());
    assert_eq!(std::fs::read_to_string(lock_path).unwrap(), original_lock);
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["ok"], false);
}

fn compile_json_at_default_path(root: &std::path::Path, entry: &str) -> serde_json::Value {
    let output = al(&["compile", root.to_str().unwrap(), entry, "--json"]);
    assert!(
        output.status.success(),
        "compile {entry} failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn default_compile_paths_do_not_collide_for_distinct_entries() {
    let temp = tempfile::tempdir().unwrap();
    std::fs::create_dir(temp.path().join("src")).unwrap();
    std::fs::write(
        temp.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.1\"\nsources = [\"src\"]\n",
    )
    .unwrap();
    std::fs::write(
        temp.path().join("src/a.al"),
        "agentlang 0.1;\nmodule a;\nfn b__c(value: U64) -> U64 !pure { return value; }\n",
    )
    .unwrap();
    std::fs::write(
        temp.path().join("src/a__b.al"),
        "agentlang 0.1;\nmodule a__b;\nfn c(value: U64) -> U64 !pure { return value; }\n",
    )
    .unwrap();

    let first = compile_json_at_default_path(temp.path(), "a::b__c");
    let second = compile_json_at_default_path(temp.path(), "a__b::c");
    let first_output = std::path::PathBuf::from(first["output"].as_str().unwrap());
    let second_output = std::path::PathBuf::from(second["output"].as_str().unwrap());
    assert_eq!(first_output, temp.path().join("target/agentlang/a/b__c"));
    assert_eq!(second_output, temp.path().join("target/agentlang/a__b/c"));
    assert_ne!(first_output, second_output);
}

#[test]
fn compile_reports_unbound_provider_as_a_located_provider_error() {
    let source =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/v0.1/examples/peak.al");
    let output = al(&[
        "compile",
        source.to_str().unwrap(),
        "peak::maximum",
        "--json",
    ]);
    assert_eq!(output.status.code(), Some(1));
    let response: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(response["ok"], false);
    assert_eq!(response["stage"], "provider-resolution");
    assert_eq!(
        response["source"]["path"],
        source.canonicalize().unwrap().display().to_string()
    );
    assert_eq!(response["source"]["line"], 6);
    assert!(response["error"].as_str().unwrap().contains("peak::larger"));
}

#[test]
fn compile_reports_graph_errors_separately_from_provider_errors() {
    let temporary = tempfile::tempdir().unwrap();
    let source = temporary.path().join("invalid.al");
    std::fs::write(&source, "this is not AgentLang\n").unwrap();
    let output = al(&[
        "compile",
        source.to_str().unwrap(),
        "invalid::missing",
        "--json",
    ]);
    assert_eq!(output.status.code(), Some(1));
    let response: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(response["ok"], false);
    assert_eq!(response["stage"], "graph");
}

#[test]
fn compile_reports_unsupported_region_with_a_source_location() {
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/v0.2/examples/domains.al");
    let output = al(&[
        "compile",
        source.to_str().unwrap(),
        "domains::query",
        "--json",
    ]);
    assert_eq!(output.status.code(), Some(1));
    let response: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(response["ok"], false);
    assert_eq!(response["stage"], "lowering");
    assert_eq!(
        response["source"]["path"],
        source.canonicalize().unwrap().display().to_string()
    );
    assert_eq!(response["source"]["line"], 8);
    assert!(
        response["error"]
            .as_str()
            .unwrap()
            .contains("compute regions only")
    );
}

#[test]
fn compile_maps_rustc_failure_to_agentlang_source_location() {
    let temp = tempfile::tempdir().unwrap();
    std::fs::create_dir(temp.path().join("src")).unwrap();
    std::fs::write(
        temp.path().join("AgentLang.toml"),
        r#"[project]
language = "0.1"
sources = ["src"]
"#,
    )
    .unwrap();
    std::fs::write(
        temp.path().join("src/app.al"),
        r#"agentlang 0.1;
module app;
fn run(value: U64) -> U64 !pure {
    @next: U64 = core::add(value, 1u64);
    return @next;
}
"#,
    )
    .unwrap();
    let fake_bin = temp.path().join("fake-bin");
    std::fs::create_dir(&fake_bin).unwrap();
    let wrapper_source = fake_bin.join("rustc-wrapper.rs");
    std::fs::write(
        &wrapper_source,
        r##"use std::process::Command;

fn main() {
    let mut args = std::env::args().skip(1);
    let rustc = args.next().expect("Cargo passes rustc as the first argument");
    let rustc_args: Vec<String> = args.collect();
    if !rustc_args.iter().any(|argument| argument.ends_with(".rs")) {
        let status = Command::new(&rustc)
            .args(&rustc_args)
            .status()
            .expect("run rustc metadata probe");
        std::process::exit(status.code().unwrap_or(1));
    }
    eprintln!("{}", r#"{"$message_type":"diagnostic","message":"injected rustc failure","code":null,"level":"error","spans":[{"file_name":"src/lib.rs","byte_start":0,"byte_end":1,"line_start":17,"line_end":17,"column_start":1,"column_end":2,"is_primary":true,"text":[],"label":null,"suggested_replacement":null,"suggestion_applicability":null,"expansion":null}],"children":[],"rendered":null}"#);
    std::process::exit(1);
}
"##,
    )
    .unwrap();
    let fake_rustc_wrapper = fake_bin.join("rustc-wrapper");
    let wrapper_build = Command::new("rustc")
        .arg("--edition=2021")
        .arg(&wrapper_source)
        .arg("-o")
        .arg(&fake_rustc_wrapper)
        .output()
        .unwrap();
    assert!(
        wrapper_build.status.success(),
        "could not build rustc wrapper:\n{}\n{}",
        String::from_utf8_lossy(&wrapper_build.stdout),
        String::from_utf8_lossy(&wrapper_build.stderr)
    );
    let output_dir = temp.path().join("generated");
    let output = Command::new(env!("CARGO_BIN_EXE_al"))
        .args([
            "compile",
            temp.path().to_str().unwrap(),
            "app::run",
            "--output",
            output_dir.to_str().unwrap(),
        ])
        .env("RUSTC_WRAPPER", &fake_rustc_wrapper)
        .output()
        .unwrap();
    assert!(
        !output.status.success(),
        "unexpected success; stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("app.al:4:5: rustc error: injected rustc failure"),
        "{stderr}"
    );
    assert!(stderr.contains("[app::run::next]"), "{stderr}");
    let source_map: serde_json::Value = serde_json::from_slice(
        &std::fs::read(output_dir.join("agentlang-source-map.json")).unwrap(),
    )
    .unwrap();
    let entry = source_map["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["node_id"] == "next")
        .unwrap();
    assert_eq!(entry["generated_line"], 17);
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
    assert!(html.contains("Только пояснения"));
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
fn interactive_viewer_saves_and_reloads_layout_without_export_steps() {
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
    let child = Command::new(env!("CARGO_BIN_EXE_al"))
        .args(["view", temp.path().to_str().unwrap()])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut viewer = RunningViewer(child);
    let stdout = viewer.0.stdout.take().unwrap();
    let mut output = BufReader::new(stdout);
    let mut ready = String::new();
    output.read_line(&mut ready).unwrap();
    assert!(
        ready.starts_with("AgentLang viewer: http://127.0.0.1:"),
        "{ready}"
    );
    let live_url = ready
        .trim()
        .strip_prefix("AgentLang viewer: http://")
        .unwrap();
    let authority = live_url.split('/').next().unwrap();
    let mut page = TcpStream::connect(authority).unwrap();
    write!(
        page,
        "GET /__agentlang/view HTTP/1.1\r\nHost: {authority}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut page_response = String::new();
    page.read_to_string(&mut page_response).unwrap();
    assert!(page_response.starts_with("HTTP/1.1 200 OK"));
    assert!(page_response.contains("Execution flow graph"));
    let layout = r#"{"schema":1,"positions":{"flow":{"a::f::@return":{"x":120,"y":240}}}}"#;
    let mut save = TcpStream::connect(authority).unwrap();
    write!(
        save,
        "PUT /__agentlang/layout HTTP/1.1\r\nHost: {authority}\r\nOrigin: http://{authority}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{layout}",
        layout.len()
    )
    .unwrap();
    let mut save_response = String::new();
    save.read_to_string(&mut save_response).unwrap();
    assert!(
        save_response.starts_with("HTTP/1.1 204 No Content"),
        "{save_response}"
    );
    let sidecar = temp.path().join("agentlang-presentation.json");
    let persisted =
        al_view::PresentationLayout::parse_json(&std::fs::read_to_string(&sidecar).unwrap())
            .unwrap();
    assert_eq!(
        persisted.position("flow", "a::f::@return").unwrap().x,
        120.0
    );
    let mut refreshed = TcpStream::connect(authority).unwrap();
    write!(
        refreshed,
        "GET /__agentlang/view HTTP/1.1\r\nHost: {authority}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut refreshed_response = String::new();
    refreshed.read_to_string(&mut refreshed_response).unwrap();
    assert!(refreshed_response.contains("data-layout-x=\"120\""));
    drop(output);
    let restarted = Command::new(env!("CARGO_BIN_EXE_al"))
        .args(["view", temp.path().to_str().unwrap()])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut restarted_viewer = RunningViewer(restarted);
    let mut restarted_output = BufReader::new(restarted_viewer.0.stdout.take().unwrap());
    let mut restarted_url = String::new();
    restarted_output.read_line(&mut restarted_url).unwrap();
    let mut restarted_sidecar = String::new();
    restarted_output.read_line(&mut restarted_sidecar).unwrap();
    assert!(restarted_sidecar.contains("agentlang-presentation.json"));
    let restarted_url = restarted_url
        .trim()
        .strip_prefix("AgentLang viewer: http://")
        .unwrap();
    let restarted_authority = restarted_url.split('/').next().unwrap();
    let mut restored = TcpStream::connect(restarted_authority).unwrap();
    write!(
        restored,
        "GET /__agentlang/view HTTP/1.1\r\nHost: {restarted_authority}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut restored_response = String::new();
    restored.read_to_string(&mut restored_response).unwrap();
    assert!(restored_response.contains("data-layout-x=\"120\""));
    assert!(restored_response.contains("data-layout-y=\"240\""));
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
fn missing_effectful_bindings_block_compile_but_leave_graph_inspection_available() {
    let source = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/v0.1/examples/alerts.al"
    );
    let compile = al(&["compile", source, "alerts::run", "--json"]);
    assert_eq!(compile.status.code(), Some(1));
    let failure: serde_json::Value = serde_json::from_slice(&compile.stdout).unwrap();
    assert_eq!(failure["stage"], "provider-resolution");
    assert!(failure["error"].as_str().unwrap().contains("alerts::"));
    assert!(matches!(
        failure["source"]["declaration"].as_str(),
        Some("alerts::load" | "alerts::save")
    ));

    let graph = al(&["graph", "--json", source]);
    assert!(graph.status.success(), "{:?}", graph);
    let project: serde_json::Value = serde_json::from_slice(&graph.stdout).unwrap();
    assert_eq!(project["externals"].as_array().unwrap().len(), 2);
    assert!(
        project["graphs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["target"] == "alerts::run")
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
