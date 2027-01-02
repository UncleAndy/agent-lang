use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use al_rust::{BuildProfile, NativeProvider, ProviderBindings};
use sha2::{Digest, Sha256};

mod deployment_policy;
use deployment_policy::DeploymentPolicy;

#[cfg(target_os = "linux")]
mod embedded_view;
mod notes_diff;
mod patch_changes;
mod patch_transaction;
mod view_server;

const HELP: &str = "AgentLang 0.1 development tool\nUsage: al <command>\nCommands:\n  modules [PATH]  List modules in an AgentLang project\n  check [PATH]    Check an AgentLang project\n  compile PATH MODULE::FUNCTION [--output DIR] [--release] [--locked] [--graph-provider EXTERNAL=FUNCTION] [--native-provider EXTERNAL=PROVIDER-ID] [--deployment-policy PATH] [--json]  Generate and build Rust\n  revisions [--json] [PATH]  Print project-aware semantic revisions\n  patch --dry-run|--stage --old OLD --new NEW [--base-revision REV] [PATH]\n  patch --dry-run|--stage --edits EDITS.json [--base-revision REV] [PATH]\n  patch --publish STAGE_ID [--allow-protected] [PATH]\n  patch --recover [--json] [PATH]\n  callers [PATH] MODULE::FUNCTION  List direct call sites\n  impact [PATH] MODULE::FUNCTION   List transitive dependents\n  describe [PATH] MODULE::FUNCTION  Show a function and its nodes\n  graph [PATH] [MODULE::FUNCTION]   Show project or function graph edges\n  notes check [--strict] [--json] [PATH]  Validate human notes\n  notes diff CURRENT.hum PROPOSED.hum  Compare note files without editing them\n  view [PATH]     Open the local graph viewer and auto-save node positions\n  view --export PATH OUTPUT [--layout FILE]  Export a static graph page\nOptions:\n  --json       Print JSON\n";

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let Some(command) = args.next() else {
        eprint!("{HELP}");
        return ExitCode::from(2);
    };
    if command == "--help" || command == "-h" {
        print!("{HELP}");
        ExitCode::SUCCESS
    } else if command == "--version" || command == "-V" {
        println!("al {}", env!("CARGO_PKG_VERSION"));
        ExitCode::SUCCESS
    } else if command == "view" {
        run_view(args.collect())
    } else if command == "compile" {
        run_compile(args.collect())
    } else if command == "revisions" {
        run_revisions(args.collect())
    } else if command == "patch" {
        run_patch(args.collect())
    } else if command == "notes" {
        run_notes(args.collect())
    } else if matches!(
        command.as_str(),
        "callers" | "impact" | "describe" | "graph"
    ) {
        run_query(&command, args.collect())
    } else if command == "modules" || command == "check" {
        run(command, args.collect())
    } else {
        eprintln!("unknown command {command:?}");
        print!("{HELP}");
        ExitCode::from(2)
    }
}

fn source_location_report(
    source_path: &Path,
    source_span: &al_core::SourceSpan,
    declaration: &str,
) -> serde_json::Value {
    serde_json::json!({
        "path": source_path.display().to_string(),
        "line": source_span.line_start,
        "column": source_span.column_start,
        "declaration": declaration,
    })
}

fn backend_error_source(error: &al_rust::BackendError) -> Option<serde_json::Value> {
    match error {
        al_rust::BackendError::ProviderNotBound {
            target,
            source_path,
            source_span,
        } => Some(source_location_report(source_path, source_span, target)),
        al_rust::BackendError::Unsupported {
            target,
            source_path: Some(source_path),
            span: Some(source_span),
            ..
        } => Some(source_location_report(source_path, source_span, target)),
        _ => None,
    }
}

fn compile_error_report(entry: &str, error: &al_rust::BackendError) -> serde_json::Value {
    let mut report = serde_json::json!({
        "schema": 1,
        "ok": false,
        "stage": error.stage(),
        "entry": entry,
        "error": error.to_string(),
    });
    if let Some(source) = backend_error_source(error) {
        report["source"] = source;
    }
    report
}

fn parse_function_address(qualified_name: &str) -> Option<al_core::FunctionAddress> {
    let (module_path, function) = qualified_name.rsplit_once("::")?;
    if function.is_empty() || module_path.split("::").any(str::is_empty) {
        return None;
    }
    Some(al_core::FunctionAddress {
        module_path: module_path.to_owned(),
        function: function.to_owned(),
    })
}

fn parse_graph_provider_binding(
    binding_text: &str,
) -> Option<(al_core::FunctionAddress, al_core::FunctionAddress)> {
    let (external, provider) = binding_text.split_once('=')?;
    if provider.contains('=') {
        return None;
    }
    Some((
        parse_function_address(external)?,
        parse_function_address(provider)?,
    ))
}

fn parse_native_provider_binding(
    binding_text: &str,
) -> Option<(al_core::FunctionAddress, NativeProvider)> {
    let (external, provider_id) = binding_text.split_once('=')?;
    if provider_id.contains('=') {
        return None;
    }
    let provider = match provider_id {
        id if id == NativeProvider::UnsignedMaximumV1.id() => NativeProvider::UnsignedMaximumV1,
        id if id == NativeProvider::JsonHostCallbackV2.id() => NativeProvider::JsonHostCallbackV2,
        _ => return None,
    };
    Some((parse_function_address(external)?, provider))
}

fn load_deployment_policy(
    path: Option<&Path>,
    required_effects: &BTreeSet<String>,
    required_provider_grants: &BTreeSet<String>,
) -> Result<Option<DeploymentPolicy>, String> {
    let Some(path) = path else {
        return missing_policy_error(required_effects, required_provider_grants);
    };
    let policy = DeploymentPolicy::load(path)?;
    validate_deployment_grants(&policy, required_effects, required_provider_grants)?;
    Ok(Some(policy))
}

fn missing_policy_error(
    required_effects: &BTreeSet<String>,
    required_provider_grants: &BTreeSet<String>,
) -> Result<Option<DeploymentPolicy>, String> {
    let requirements = [
        format_required_grants("effect", required_effects),
        format_required_grants("provider", required_provider_grants),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>();
    if requirements.is_empty() {
        return Ok(None);
    }
    Err(format!(
        "selected entry or provider requires --deployment-policy; required {}",
        requirements.join("; ")
    ))
}

fn format_required_grants(label: &str, grants: &BTreeSet<String>) -> Option<String> {
    (!grants.is_empty()).then(|| {
        format!(
            "{label} grants: {}",
            grants.iter().cloned().collect::<Vec<_>>().join(", ")
        )
    })
}

fn validate_deployment_grants(
    policy: &DeploymentPolicy,
    required_effects: &BTreeSet<String>,
    required_provider_grants: &BTreeSet<String>,
) -> Result<(), String> {
    let missing_effects = policy.missing_required_grants(required_effects);
    if !missing_effects.is_empty() {
        return Err(format!(
            "deployment policy is missing grants: {}",
            missing_effects.join(", ")
        ));
    }
    let missing_provider_grants = policy.missing_required_provider_grants(required_provider_grants);
    if !missing_provider_grants.is_empty() {
        return Err(format!(
            "deployment policy is missing provider grants: {}",
            missing_provider_grants.join(", ")
        ));
    }
    Ok(())
}

fn required_provider_grants(generated: &al_rust::GeneratedProject) -> BTreeSet<String> {
    generated
        .provider_bindings
        .native
        .values()
        .flat_map(|provider| {
            provider
                .required_deployment_grants()
                .iter()
                .map(move |capability| format!("{}::{capability}", provider.id()))
        })
        .collect()
}

fn deployment_policy_error(entry: &str, output_dir: &Path, error: String, json: bool) -> ExitCode {
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "schema": 1,
                "ok": false,
                "stage": "deployment-policy",
                "entry": entry,
                "output": output_dir,
                "error": error,
            }))
            .unwrap()
        );
    } else {
        eprintln!("deployment policy rejected: {error}");
    }
    ExitCode::FAILURE
}

fn run_compile(args: Vec<String>) -> ExitCode {
    let mut positional = Vec::new();
    let mut output_dir = None;
    let mut profile = BuildProfile::Debug;
    let mut locked = false;
    let mut json = false;
    let mut graph_provider_bindings = BTreeMap::new();
    let mut native_provider_bindings = BTreeMap::new();
    let mut deployment_policy_path = None;
    let mut arguments = args.into_iter();
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--release" => profile = BuildProfile::Release,
            "--locked" => locked = true,
            "--json" => json = true,
            "--output" | "-o" => {
                let Some(value) = arguments.next() else {
                    eprintln!("--output requires a directory");
                    return ExitCode::from(2);
                };
                output_dir = Some(PathBuf::from(value));
            }
            "--graph-provider" => {
                let Some(binding_text) = arguments.next() else {
                    eprintln!("--graph-provider requires EXTERNAL=FUNCTION");
                    return ExitCode::from(2);
                };
                let Some((external, provider)) = parse_graph_provider_binding(&binding_text) else {
                    eprintln!("--graph-provider requires MODULE::FUNCTION=MODULE::FUNCTION");
                    return ExitCode::from(2);
                };
                if native_provider_bindings.contains_key(&external) {
                    eprintln!(
                        "duplicate provider binding for {}::{}",
                        external.module_path, external.function
                    );
                    return ExitCode::from(2);
                }
                if graph_provider_bindings
                    .insert(external.clone(), provider)
                    .is_some()
                {
                    eprintln!(
                        "duplicate --graph-provider binding for {}::{}",
                        external.module_path, external.function
                    );
                    return ExitCode::from(2);
                }
            }
            "--native-provider" => {
                let Some(binding_text) = arguments.next() else {
                    eprintln!("--native-provider requires EXTERNAL=PROVIDER-ID");
                    return ExitCode::from(2);
                };
                let Some((external, provider)) = parse_native_provider_binding(&binding_text)
                else {
                    eprintln!("--native-provider requires MODULE::FUNCTION=APPROVED-PROVIDER-ID");
                    return ExitCode::from(2);
                };
                if graph_provider_bindings.contains_key(&external)
                    || native_provider_bindings
                        .insert(external.clone(), provider)
                        .is_some()
                {
                    eprintln!(
                        "duplicate provider binding for {}::{}",
                        external.module_path, external.function
                    );
                    return ExitCode::from(2);
                }
            }
            "--deployment-policy" => {
                let Some(value) = arguments.next() else {
                    eprintln!("--deployment-policy requires a path");
                    return ExitCode::from(2);
                };
                if deployment_policy_path
                    .replace(PathBuf::from(value))
                    .is_some()
                {
                    eprintln!("duplicate --deployment-policy option");
                    return ExitCode::from(2);
                }
            }
            value if value.starts_with("--") => {
                eprintln!("unknown option {value:?}");
                return ExitCode::from(2);
            }
            _ => positional.push(argument),
        }
    }
    if positional.len() != 2 {
        eprintln!(
            "usage: al compile PATH MODULE::FUNCTION [--output DIR] [--release] [--locked] [--graph-provider EXTERNAL=FUNCTION] [--native-provider EXTERNAL=PROVIDER-ID] [--deployment-policy PATH] [--json]"
        );
        return ExitCode::from(2);
    }

    let project_path = Path::new(&positional[0]);
    let entry = &positional[1];
    let provider_bindings = ProviderBindings {
        graph: graph_provider_bindings,
        native: native_provider_bindings,
    };
    let generated = match al_rust::compile_project_with_provider_bindings(
        project_path,
        entry,
        profile,
        &provider_bindings,
    ) {
        Ok(generated) => generated,
        Err(error) => {
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&compile_error_report(entry, &error)).unwrap()
                );
            } else {
                eprintln!("Rust lowering failed: {error}");
            }
            return ExitCode::FAILURE;
        }
    };
    let default_root = if project_path.is_file() {
        project_path.parent().unwrap_or_else(|| Path::new("."))
    } else {
        project_path
    };
    let output_dir = output_dir.unwrap_or_else(|| {
        entry
            .split("::")
            .fold(default_root.join("target/agentlang"), |path, component| {
                path.join(component)
            })
    });
    let provider_grants = required_provider_grants(&generated);
    let deployment_policy = match load_deployment_policy(
        deployment_policy_path.as_deref(),
        &generated.required_effects,
        &provider_grants,
    ) {
        Ok(policy) => policy,
        Err(error) => return deployment_policy_error(entry, &output_dir, error, json),
    };
    if locked
        && let Err(error) = validate_build_lock(&output_dir, &generated, deployment_policy.as_ref())
    {
        if json {
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "schema": 1,
                    "ok": false,
                    "stage": "build-lock",
                    "entry": entry,
                    "output": output_dir,
                    "error": error,
                }))
                .unwrap()
            );
        } else {
            eprintln!("locked build rejected: {error}");
        }
        return ExitCode::FAILURE;
    }
    let has_previous_lock = output_dir.join("agentlang-build-lock.json").is_file();
    let write_result = if locked || has_previous_lock {
        generated.write_to_preserving_build_lock(&output_dir)
    } else {
        generated.write_to(&output_dir)
    };
    if let Err(error) = write_result {
        if json {
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "schema": 1,
                    "ok": false,
                    "stage": "write-generated-project",
                    "entry": entry,
                    "error": error.to_string(),
                }))
                .unwrap()
            );
        } else {
            eprintln!("cannot write generated Rust project: {error}");
        }
        return ExitCode::FAILURE;
    }

    if let Err(error) = ensure_generated_lockfile(&output_dir) {
        if json {
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "schema": 1,
                    "ok": false,
                    "stage": "dependency-lock",
                    "entry": entry,
                    "output": output_dir,
                    "error": error,
                }))
                .unwrap()
            );
        } else {
            eprintln!("cannot resolve generated Cargo lock: {error}");
        }
        return ExitCode::FAILURE;
    }

    let mut cargo = Command::new(env!("AGENTLANG_BUILT_CARGO_PATH"));
    cargo
        .arg("build")
        .arg("--offline")
        .arg("--locked")
        .arg("--message-format=json")
        .arg("--manifest-path")
        .arg(output_dir.join("Cargo.toml"))
        .env("RUSTC", env!("AGENTLANG_BUILT_RUSTC_PATH"))
        .env("CARGO_TARGET_DIR", output_dir.join("target"));
    if generated.profile == BuildProfile::Release {
        cargo.arg("--release");
    }
    let build = match cargo.output() {
        Ok(build) => build,
        Err(error) => {
            eprintln!("cannot run Cargo for generated project: {error}");
            return ExitCode::FAILURE;
        }
    };
    if !build.status.success() {
        let mut diagnostics = Vec::new();
        for line in String::from_utf8_lossy(&build.stdout).lines() {
            let Ok(message) = serde_json::from_str::<serde_json::Value>(line) else {
                continue;
            };
            if message.get("reason").and_then(serde_json::Value::as_str) != Some("compiler-message")
            {
                continue;
            }
            let compiler_message = &message["message"];
            let level = compiler_message["level"].as_str().unwrap_or("error");
            let text = compiler_message["message"]
                .as_str()
                .unwrap_or("Rust compiler error");
            if let Some(source) = generated.map_rustc_diagnostic(line) {
                diagnostics.push(serde_json::json!({
                    "stage": "rustc",
                    "message": text,
                    "level": level,
                    "source": {
                        "path": source.source_path.display().to_string(),
                        "line": source.source_span.line_start,
                        "column": source.source_span.column_start,
                        "module": source.module,
                        "function": source.function,
                        "node": source.node_id,
                    }
                }));
            } else {
                diagnostics.push(serde_json::json!({
                    "stage": "rustc",
                    "message": text,
                    "level": level,
                }));
            }
        }
        if json {
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "schema": 1,
                    "ok": false,
                    "stage": "rustc",
                    "entry": entry,
                    "output": output_dir,
                    "diagnostics": diagnostics,
                    "stderr": String::from_utf8_lossy(&build.stderr),
                }))
                .unwrap()
            );
        } else {
            for diagnostic in diagnostics {
                if let Some(source) = diagnostic.get("source") {
                    eprintln!(
                        "{}:{}:{}: rustc {}: {} [{}::{}::{}]",
                        source["path"].as_str().unwrap_or("<source>"),
                        source["line"].as_u64().unwrap_or(0),
                        source["column"].as_u64().unwrap_or(0),
                        diagnostic["level"].as_str().unwrap_or("error"),
                        diagnostic["message"]
                            .as_str()
                            .unwrap_or("Rust compiler error"),
                        source["module"].as_str().unwrap_or("?"),
                        source["function"].as_str().unwrap_or("?"),
                        source["node"].as_str().unwrap_or("?"),
                    );
                } else {
                    eprintln!(
                        "rustc {}: {}",
                        diagnostic["level"].as_str().unwrap_or("error"),
                        diagnostic["message"]
                            .as_str()
                            .unwrap_or("Rust compiler error"),
                    );
                }
            }
            eprint!("{}", String::from_utf8_lossy(&build.stderr));
            eprintln!("generated Cargo project: {}", output_dir.display());
        }
        return ExitCode::FAILURE;
    }

    if !locked
        && let Err(error) =
            write_deployment_policy_artifact(&output_dir, deployment_policy.as_ref())
    {
        return deployment_policy_error(entry, &output_dir, error, json);
    }

    if let Err(error) = record_build_provenance(&output_dir, &generated, deployment_policy.as_ref())
    {
        eprintln!("cannot record generated build provenance: {error}");
        return ExitCode::FAILURE;
    }

    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "schema": 1,
                "ok": true,
                "stage": "built",
                "entry": entry,
                "profile": generated.profile.as_str(),
                "output": output_dir,
                "source_map": output_dir.join("agentlang-source-map.json"),
                "native_providers": output_dir.join("agentlang-native-providers.json"),
                "deployment_policy": deployment_policy.as_ref().map(|_| output_dir.join("agentlang-deployment-policy.json")),
                "build_lock": output_dir.join("agentlang-build-lock.json"),
                "semantic_build_key": generated.semantic_build_key,
            }))
            .unwrap()
        );
    } else {
        println!(
            "built Rust backend for {entry} ({}) at {}",
            generated.profile.as_str(),
            output_dir.display()
        );
    }
    if !build.stderr.is_empty() {
        eprint!("{}", String::from_utf8_lossy(&build.stderr));
    }
    ExitCode::SUCCESS
}

fn ensure_generated_lockfile(root: &Path) -> Result<(), String> {
    let lock = root.join("Cargo.lock");
    if lock.is_file() {
        return Ok(());
    }
    let output = Command::new(env!("AGENTLANG_BUILT_CARGO_PATH"))
        .args(["generate-lockfile", "--offline", "--manifest-path"])
        .arg(root.join("Cargo.toml"))
        .env("RUSTC", env!("AGENTLANG_BUILT_RUSTC_PATH"))
        .output()
        .map_err(|error| error.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).into_owned())
    }
}

fn write_deployment_policy_artifact(
    root: &Path,
    policy: Option<&DeploymentPolicy>,
) -> Result<(), String> {
    let artifact = root.join("agentlang-deployment-policy.json");
    match policy {
        Some(policy) => {
            std::fs::write(artifact, policy.canonical_json()).map_err(|error| error.to_string())
        }
        None => match std::fs::remove_file(artifact) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.to_string()),
        },
    }
}

fn record_build_provenance(
    root: &Path,
    generated: &al_rust::GeneratedProject,
    deployment_policy: Option<&DeploymentPolicy>,
) -> Result<(), String> {
    let cargo_program = env!("AGENTLANG_BUILT_CARGO_PATH");
    let rustc_program = env!("AGENTLANG_BUILT_RUSTC_PATH");
    let cargo = require_pinned_version(cargo_program, env!("AGENTLANG_BUILT_CARGO_VERSION"))?;
    let rustc = require_pinned_version(rustc_program, env!("AGENTLANG_BUILT_RUSTC_VERSION"))?;
    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    let provenance = serde_json::json!({
        "schema": 1,
        "implementation": {
            "package": "al-cli",
            "version": env!("CARGO_PKG_VERSION"),
            "executable_sha256": file_sha256(&executable)?,
        },
        "toolchain": {
            "cargo": cargo,
            "cargo_executable": cargo_program,
            "cargo_sha256": file_sha256(Path::new(cargo_program))?,
            "rustc": rustc,
            "rustc_executable": rustc_program,
            "rustc_sha256": file_sha256(Path::new(rustc_program))?,
            "cargo_build_target": std::env::var("CARGO_BUILD_TARGET").ok(),
        },
        "inputs": build_input_hashes(root, deployment_policy)?,
        "selection_artifact_sha256": file_sha256(&root.join("agentlang-native-providers.json"))?,
        "build": { "command": build_args(generated.profile), "target_dir": "target" },
    });
    update_build_lock(
        root,
        &generated.build_lock_json(),
        provenance,
        deployment_policy,
    )
}

fn validate_build_lock(
    root: &Path,
    generated: &al_rust::GeneratedProject,
    deployment_policy: Option<&DeploymentPolicy>,
) -> Result<(), String> {
    let path = root.join("agentlang-build-lock.json");
    let bytes =
        std::fs::read(&path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let lock: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|error| format!("invalid build lock: {error}"))?;
    validate_lock_selection(&lock, generated, deployment_policy)?;
    let provenance = locked_provenance(&lock)?;
    validate_locked_inputs(root, provenance, generated, deployment_policy)?;
    validate_locked_implementation(provenance)?;
    validate_locked_toolchain(provenance)
}

fn validate_lock_selection(
    lock: &serde_json::Value,
    generated: &al_rust::GeneratedProject,
    deployment_policy: Option<&DeploymentPolicy>,
) -> Result<(), String> {
    if lock["schema"].as_u64() != Some(1) || lock["backend"].as_str() != Some("rust") {
        return Err("unsupported build-lock schema or backend".to_string());
    }
    if lock["semantic_build_key"].as_str() != Some(generated.semantic_build_key.as_str()) {
        return Err(
            "requested entry, profile, source or provider selection differs from the lock"
                .to_string(),
        );
    }
    validate_locked_policy_selection(lock.get("deployment_policy"), deployment_policy)
}

fn validate_locked_policy_selection(
    locked_policy: Option<&serde_json::Value>,
    requested_policy: Option<&DeploymentPolicy>,
) -> Result<(), String> {
    let (Some(locked), Some(requested)) = (locked_policy, requested_policy) else {
        return if locked_policy.is_none() && requested_policy.is_none() {
            Ok(())
        } else {
            Err("requested deployment policy differs from the lock".to_string())
        };
    };
    let expected_hash = bytes_sha256(requested.canonical_json().as_bytes());
    if locked["schema"].as_u64() != Some(1)
        || locked["sha256"].as_str() != Some(expected_hash.as_str())
        || locked["grants"] != serde_json::Value::Array(requested.grant_values())
        || locked["provider_grants"] != serde_json::Value::Array(requested.provider_grant_values())
    {
        return Err("requested deployment policy differs from the lock".to_string());
    }
    Ok(())
}

fn locked_provenance(lock: &serde_json::Value) -> Result<&serde_json::Value, String> {
    lock.get("provenance")
        .ok_or_else(|| "build lock has no successful-build provenance".to_string())
}

fn validate_locked_inputs(
    root: &Path,
    provenance: &serde_json::Value,
    generated: &al_rust::GeneratedProject,
    deployment_policy: Option<&DeploymentPolicy>,
) -> Result<(), String> {
    let inputs = provenance["inputs"]
        .as_object()
        .ok_or_else(|| "build lock has no input hashes".to_string())?;
    validate_locked_input_files(root, inputs, deployment_policy)?;
    validate_generated_inputs(inputs, generated)?;
    validate_selection_artifact(root, provenance)?;
    validate_locked_policy_artifact(root, provenance, deployment_policy)
}

fn validate_locked_input_files(
    root: &Path,
    inputs: &serde_json::Map<String, serde_json::Value>,
    deployment_policy: Option<&DeploymentPolicy>,
) -> Result<(), String> {
    for name in [
        "Cargo.toml",
        "Cargo.lock",
        "src/lib.rs",
        "agentlang-abi-v1.h",
        "agentlang-abi-v2.h",
    ] {
        let expected = recorded_input_hash(inputs, name)?;
        if file_sha256(&root.join(name))? != expected {
            return Err(format!("locked input changed: {name}"));
        }
    }
    validate_policy_input_file(root, inputs, deployment_policy)
}

fn validate_policy_input_file(
    root: &Path,
    inputs: &serde_json::Map<String, serde_json::Value>,
    policy: Option<&DeploymentPolicy>,
) -> Result<(), String> {
    let name = "agentlang-deployment-policy.json";
    if inputs.contains_key(name) != policy.is_some() {
        return Err("locked deployment policy input is inconsistent".to_string());
    }
    if policy.is_some() && file_sha256(&root.join(name))? != recorded_input_hash(inputs, name)? {
        return Err(format!("locked input changed: {name}"));
    }
    Ok(())
}

fn recorded_input_hash<'a>(
    inputs: &'a serde_json::Map<String, serde_json::Value>,
    name: &str,
) -> Result<&'a str, String> {
    inputs
        .get(name)
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| format!("build lock has no hash for {name}"))
}

fn validate_generated_inputs(
    inputs: &serde_json::Map<String, serde_json::Value>,
    generated: &al_rust::GeneratedProject,
) -> Result<(), String> {
    if bytes_sha256(generated.cargo_toml.as_bytes()) != recorded_input_hash(inputs, "Cargo.toml")?
        || bytes_sha256(generated.lib_rs.as_bytes()) != recorded_input_hash(inputs, "src/lib.rs")?
    {
        return Err("generated Rust project differs from the locked inputs".to_string());
    }
    Ok(())
}

fn validate_selection_artifact(root: &Path, provenance: &serde_json::Value) -> Result<(), String> {
    let expected = provenance["selection_artifact_sha256"]
        .as_str()
        .ok_or_else(|| "build lock has no provider-selection hash".to_string())?;
    if file_sha256(&root.join("agentlang-native-providers.json"))? != expected {
        return Err("native provider selection differs from the locked artifact".to_string());
    }
    Ok(())
}

fn validate_locked_policy_artifact(
    root: &Path,
    provenance: &serde_json::Value,
    policy: Option<&DeploymentPolicy>,
) -> Result<(), String> {
    let Some(policy) = policy else {
        return Ok(());
    };
    let expected = bytes_sha256(policy.canonical_json().as_bytes());
    let recorded = recorded_input_hash(
        provenance["inputs"]
            .as_object()
            .ok_or_else(|| "build lock has no input hashes".to_string())?,
        "agentlang-deployment-policy.json",
    )?;
    if expected != recorded
        || file_sha256(&root.join("agentlang-deployment-policy.json"))? != expected
    {
        return Err("deployment policy differs from the locked artifact".to_string());
    }
    Ok(())
}

fn validate_locked_implementation(provenance: &serde_json::Value) -> Result<(), String> {
    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    if provenance["implementation"]["executable_sha256"].as_str()
        != Some(file_sha256(&executable)?.as_str())
    {
        return Err("compiler executable differs from the locked implementation".to_string());
    }
    Ok(())
}

fn validate_locked_toolchain(provenance: &serde_json::Value) -> Result<(), String> {
    for (tool, program) in [
        ("cargo", env!("AGENTLANG_BUILT_CARGO_PATH")),
        ("rustc", env!("AGENTLANG_BUILT_RUSTC_PATH")),
    ] {
        validate_toolchain_program(provenance, tool, program)?;
    }
    validate_locked_target(provenance)
}

fn validate_toolchain_program(
    provenance: &serde_json::Value,
    tool: &str,
    program: &str,
) -> Result<(), String> {
    let toolchain = &provenance["toolchain"];
    let executable_key = format!("{tool}_executable");
    let hash_key = format!("{tool}_sha256");
    if toolchain[executable_key].as_str() != Some(program)
        || toolchain[hash_key].as_str() != Some(file_sha256(Path::new(program))?.as_str())
    {
        return Err(format!("{tool} differs from the locked toolchain"));
    }
    Ok(())
}

fn validate_locked_target(provenance: &serde_json::Value) -> Result<(), String> {
    let current_target = std::env::var("CARGO_BUILD_TARGET").ok();
    let locked_target = provenance["toolchain"]["cargo_build_target"]
        .as_str()
        .map(str::to_owned);
    if current_target != locked_target {
        return Err("Cargo target differs from the locked build".to_string());
    }
    Ok(())
}

fn tool_version(program: &str, args: &[&str]) -> Result<String, String> {
    let output = Command::new(program)
        .args(args)
        .output()
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .collect::<Vec<_>>()
        .join(";"))
}

fn require_pinned_version(program: &str, expected: &str) -> Result<String, String> {
    let actual = tool_version(program, &["--version", "--verbose"])?;
    if actual == expected {
        Ok(actual)
    } else {
        Err(format!(
            "toolchain mismatch for {program}: expected {expected}, found {actual}"
        ))
    }
}

fn file_sha256(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(bytes_sha256(&bytes))
}

fn bytes_sha256(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let hex = digest
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    format!("sha256:{hex}")
}

fn build_input_hashes(
    root: &Path,
    deployment_policy: Option<&DeploymentPolicy>,
) -> Result<serde_json::Map<String, serde_json::Value>, String> {
    let mut inputs = serde_json::Map::new();
    for name in [
        "Cargo.toml",
        "Cargo.lock",
        "src/lib.rs",
        "agentlang-abi-v1.h",
        "agentlang-abi-v2.h",
    ] {
        inputs.insert(
            name.to_string(),
            serde_json::Value::String(file_sha256(&root.join(name))?),
        );
    }
    if deployment_policy.is_some() {
        let name = "agentlang-deployment-policy.json";
        inputs.insert(
            name.to_string(),
            serde_json::Value::String(file_sha256(&root.join(name))?),
        );
    }
    Ok(inputs)
}

fn build_args(profile: BuildProfile) -> Vec<&'static str> {
    let mut args = vec![
        "build",
        "--offline",
        "--locked",
        "--message-format=json",
        "--manifest-path",
        "Cargo.toml",
    ];
    if profile == BuildProfile::Release {
        args.push("--release");
    }
    args
}

fn update_build_lock(
    root: &Path,
    base_lock: &str,
    provenance: serde_json::Value,
    deployment_policy: Option<&DeploymentPolicy>,
) -> Result<(), String> {
    let mut lock: serde_json::Value =
        serde_json::from_str(base_lock).map_err(|error| error.to_string())?;
    lock["provenance"] = provenance;
    set_deployment_policy_lock(&mut lock, deployment_policy);
    let json = serde_json::to_vec_pretty(&lock).map_err(|error| error.to_string())?;
    write_build_lock_atomically(root, &json)
}

fn set_deployment_policy_lock(lock: &mut serde_json::Value, policy: Option<&DeploymentPolicy>) {
    if let Some(policy) = policy {
        lock["deployment_policy"] = serde_json::json!({
            "schema": 1,
            "sha256": bytes_sha256(policy.canonical_json().as_bytes()),
            "grants": policy.grant_values(),
            "provider_grants": policy.provider_grant_values(),
        });
    } else if let Some(fields) = lock.as_object_mut() {
        fields.remove("deployment_policy");
    }
}

fn write_build_lock_atomically(root: &Path, contents: &[u8]) -> Result<(), String> {
    let path = root.join("agentlang-build-lock.json");
    let temporary = root.join(format!(".agentlang-build-lock.{}.tmp", std::process::id()));
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .map_err(|error| error.to_string())?;
    let result = stage_and_publish_build_lock(file, &temporary, &path, contents);
    if let Err(error) = result {
        return match std::fs::remove_file(&temporary) {
            Ok(()) => Err(error),
            Err(cleanup) => Err(format!(
                "{error}; cannot remove temporary build lock: {cleanup}"
            )),
        };
    }
    Ok(())
}

fn stage_and_publish_build_lock(
    mut file: std::fs::File,
    temporary: &Path,
    destination: &Path,
    contents: &[u8],
) -> Result<(), String> {
    file.write_all(contents)
        .map_err(|error| error.to_string())?;
    file.sync_all().map_err(|error| error.to_string())?;
    drop(file);
    std::fs::rename(temporary, destination).map_err(|error| error.to_string())
}

#[cfg(test)]
mod build_lock_tests {
    use super::write_build_lock_atomically;

    #[test]
    fn temporary_name_collision_preserves_the_existing_file() {
        let root = tempfile::tempdir().unwrap();
        let temporary = root
            .path()
            .join(format!(".agentlang-build-lock.{}.tmp", std::process::id()));
        std::fs::write(&temporary, b"keep this file").unwrap();
        assert!(write_build_lock_atomically(root.path(), b"new lock").is_err());
        assert_eq!(std::fs::read(temporary).unwrap(), b"keep this file");
    }
}

fn run(command: String, args: Vec<String>) -> ExitCode {
    let mut json = false;
    let mut path = ".".to_string();
    for arg in args {
        if arg == "--json" {
            json = true;
        } else if !arg.starts_with("--") {
            path = arg;
        } else {
            eprintln!("unknown option {arg:?}");
            return ExitCode::from(2);
        }
    }
    let result = al_core::load_project(Path::new(&path));
    match result {
        Ok(project) => {
            if command == "check" {
                // Static checks cover only part of the 0.1 semantics; do not imply a complete type checker.
                if json {
                    println!("{}", serde_json::to_string_pretty(&serde_json::json!({"schema":1,"level":"partial-semantic","valid":true,"language":project.language,"modules":project.modules.len(),"entry":project.entry})).unwrap());
                } else {
                    println!(
                        "ok: partial semantic checks only; full validation is not implemented ({} module(s))",
                        project.modules.len()
                    );
                }
                ExitCode::SUCCESS
            } else {
                if json {
                    let map = project
                        .modules
                        .iter()
                        .map(|(name, m)| {
                            (
                                name.clone(),
                                serde_json::json!(m.path.file_name().unwrap().to_string_lossy()),
                            )
                        })
                        .collect::<serde_json::Map<_, _>>();
                    println!("{}", serde_json::to_string_pretty(&serde_json::json!({"schema":1,"language":project.language,"entry":project.entry,"modules":map})).unwrap());
                } else {
                    for (name, module) in &project.modules {
                        println!(
                            "{name} ({}) functions={:?}",
                            module.path.display(),
                            module
                                .functions
                                .iter()
                                .map(|f| f.name.as_str())
                                .collect::<Vec<_>>()
                        );
                    }
                }
                ExitCode::SUCCESS
            }
        }
        Err(error) => {
            eprintln!("{error}");
            if command == "check" {
                if json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "schema": 1,
                            "level": "partial-semantic",
                            "valid": false,
                            "error": error.to_string(),
                            "diagnostic": error.diagnostic().map(diagnostic_json),
                        }))
                        .unwrap()
                    );
                } else {
                    eprintln!("partial-semantic check failed; not complete validation");
                }
            }
            ExitCode::FAILURE
        }
    }
}

fn diagnostic_json(diagnostic: &al_core::Diagnostic) -> serde_json::Value {
    let location_json = |location: &al_core::DiagnosticLocation| {
        serde_json::json!({
            "path": location.path.display().to_string(),
            "span": {
                "byte_start": location.span.byte_start,
                "byte_end": location.span.byte_end,
                "line_start": location.span.line_start,
                "column_start": location.span.column_start,
                "line_end": location.span.line_end,
                "column_end": location.span.column_end,
            }
        })
    };
    serde_json::json!({
        "reason_code": diagnostic.reason_code,
        "message": diagnostic.message,
        "primary": location_json(&diagnostic.primary),
        "symbol_path": diagnostic.symbol_path,
        "node_id": diagnostic.node_id,
        "related": diagnostic.related.iter().map(location_json).collect::<Vec<_>>(),
    })
}

fn run_query(command: &str, args: Vec<String>) -> ExitCode {
    let mut json = false;
    let mut positional = Vec::new();
    for arg in args {
        if arg == "--json" {
            json = true;
        } else if arg.starts_with("--") {
            eprintln!("unknown option {arg:?}");
            return ExitCode::from(2);
        } else {
            positional.push(arg);
        }
    }
    if positional.len() != 2 && !(command == "graph" && positional.len() == 1) {
        eprintln!("usage: al {command} [--json] PATH [MODULE::FUNCTION]");
        return ExitCode::from(2);
    }
    let project = match al_core::load_project(Path::new(&positional[0])) {
        Ok(project) => project,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    if command == "graph" && positional.len() == 1 {
        let graphs = project
            .modules
            .values()
            .flat_map(|module| {
                module.bodies.iter().map(move |body| {
                    let target = format!("{}::{}", module.name, body.function);
                    graph_json(body, &target)
                })
            })
            .collect::<Vec<_>>();
        if json {
            let externals = project
                .modules
                .values()
                .flat_map(|module| {
                    module.external.iter().map(move |signature| {
                        serde_json::json!({
                            "target":format!("{}::{}", module.name, signature.name),
                            "arg_types":signature.arg_types, "returns":signature.returns,
                            "effects":signature.effects
                        })
                    })
                })
                .collect::<Vec<_>>();
            println!(
                "{}",
                serde_json::json!({"schema":1,"graphs":graphs,"externals":externals})
            );
        } else {
            for graph in &graphs {
                println!(
                    "{}",
                    graph["target"].as_str().expect("graph target is text")
                );
            }
        }
        return ExitCode::SUCCESS;
    }
    let target = &positional[1];
    let known = target
        .rsplit_once("::")
        .is_some_and(|(module_name, function)| {
            project.modules.get(module_name).is_some_and(|module| {
                module
                    .functions
                    .iter()
                    .chain(&module.external)
                    .any(|signature| signature.name == function)
            })
        });
    if !known {
        eprintln!("unknown function {target:?}");
        return ExitCode::FAILURE;
    }
    if command == "graph" {
        let (module_name, function) = target.rsplit_once("::").expect("target was validated");
        let Some(body) = project.modules[module_name]
            .bodies
            .iter()
            .find(|body| body.function == function)
        else {
            eprintln!("external function {target:?} has no graph body");
            return ExitCode::FAILURE;
        };
        let edges = al_core::function_edges(body);
        if json {
            println!("{}", graph_json(body, target));
        } else {
            println!("{target}:");
            for edge in edges {
                println!("  {} -{}-> {}", edge.from, edge.kind, edge.to);
            }
        }
        return ExitCode::SUCCESS;
    }
    if command == "describe" {
        let (module_name, function) = target.rsplit_once("::").expect("target was validated");
        let module = &project.modules[module_name];
        let signature = module
            .functions
            .iter()
            .chain(&module.external)
            .find(|signature| signature.name == function)
            .expect("target was validated");
        let nodes = module
            .bodies
            .iter()
            .find(|body| body.function == function)
            .map(|body| body.nodes.as_slice())
            .unwrap_or(&[]);
        if json {
            let nodes = nodes
                .iter()
                .map(|node| {
                    serde_json::json!({
                        "id":node.id,"callee":node.callee,"callbacks":node.callbacks,
                        "arguments":node.argument_values,"after":node.after,
                        "type":node.result_type,"line":node.line
                    })
                })
                .collect::<Vec<_>>();
            println!(
                "{}",
                serde_json::json!({"schema":1,"target":target,
                "signature":{"args":signature.args,"arg_types":signature.arg_types,
                    "returns":signature.returns,"effects":signature.effects},
                "nodes":nodes})
            );
        } else {
            println!(
                "{target}({:?}) -> {} effects={:?}",
                signature.arg_types, signature.returns, signature.effects
            );
            for node in nodes {
                println!(
                    "  @{}: {} = {} [{}]",
                    node.id, node.result_type, node.callee, node.line
                );
            }
        }
        return ExitCode::SUCCESS;
    }
    if command == "impact" {
        let affected = al_core::impact(&project, target);
        if json {
            println!(
                "{}",
                serde_json::json!({"schema":1,"target":target,"affected":affected})
            );
        } else {
            for function in affected {
                println!("{function}");
            }
        }
        return ExitCode::SUCCESS;
    }
    let sites = al_core::callers(&project, target);
    if json {
        let sites = sites
            .iter()
            .map(|site| {
                serde_json::json!({
                    "module": site.module,
                    "function": site.function,
                    "node": site.node,
                    "line": site.line,
                    "callback": site.callback,
                })
            })
            .collect::<Vec<_>>();
        println!(
            "{}",
            serde_json::json!({"schema":1,"target":target,"sites":sites})
        );
    } else {
        for site in sites {
            println!(
                "{}::{} @{}:{}{}",
                site.module,
                site.function,
                site.node,
                site.line,
                if site.callback { " (callback)" } else { "" }
            );
        }
    }
    ExitCode::SUCCESS
}

fn graph_json(body: &al_core::FunctionBody, target: &str) -> serde_json::Value {
    let nodes = body
        .nodes
        .iter()
        .map(|node| {
            serde_json::json!({
                "id":node.id, "callee":node.callee, "callbacks":node.callbacks,
                "arguments":node.argument_values, "type":node.result_type, "line":node.line
            })
        })
        .collect::<Vec<_>>();
    let edges = al_core::function_edges(body)
        .iter()
        .map(|edge| {
            serde_json::json!({
                "from":edge.from, "to":edge.to, "kind":edge.kind
            })
        })
        .collect::<Vec<_>>();
    serde_json::json!({"schema":1,"target":target,"nodes":nodes,"edges":edges,"return":body.return_expression})
}

fn run_notes(args: Vec<String>) -> ExitCode {
    if args.first().is_some_and(|subcommand| subcommand == "diff") {
        return run_notes_diff(args.into_iter().skip(1).collect());
    }
    if args.first().is_none_or(|subcommand| subcommand != "check") {
        eprintln!(
            "usage: al notes check [--strict] [--json] [PATH] | notes diff CURRENT.hum PROPOSED.hum"
        );
        return ExitCode::from(2);
    }
    let mut strict = false;
    let mut json = false;
    let mut path = None;
    for arg in args.into_iter().skip(1) {
        match arg.as_str() {
            "--strict" => strict = true,
            "--json" => json = true,
            _ if !arg.starts_with('-') && path.is_none() => path = Some(arg),
            _ => {
                eprintln!("unknown or duplicate notes argument {arg:?}");
                return ExitCode::from(2);
            }
        }
    }
    let source = path.unwrap_or_else(|| ".".to_owned());
    let project = match al_core::load_project(Path::new(&source)) {
        Ok(project) => project,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let notes = match al_hum::load_notes(&project) {
        Ok(notes) => notes,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let warnings = al_hum::validate_notes(&project, &notes);
    if json {
        println!(
            "{}",
            serde_json::json!({"schema":1,"notes":notes.len(),"warnings":warnings})
        );
    } else {
        for warning in &warnings {
            eprintln!("{warning}");
        }
        println!(
            "checked {} note(s), {} warning(s)",
            notes.len(),
            warnings.len()
        );
    }
    if strict && !warnings.is_empty() {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn run_notes_diff(args: Vec<String>) -> ExitCode {
    if args.len() != 2 {
        eprintln!("usage: al notes diff CURRENT.hum PROPOSED.hum");
        return ExitCode::from(2);
    }
    let current = match std::fs::read_to_string(&args[0]) {
        Ok(text) => text,
        Err(error) => return note_read_error(&args[0], error),
    };
    let proposed = match std::fs::read_to_string(&args[1]) {
        Ok(text) => text,
        Err(error) => return note_read_error(&args[1], error),
    };
    print!(
        "{}",
        notes_diff::render(&args[0], &current, &args[1], &proposed)
    );
    ExitCode::SUCCESS
}

fn note_read_error(path: &str, error: std::io::Error) -> ExitCode {
    eprintln!("cannot read note file {path:?}: {error}");
    ExitCode::FAILURE
}

struct ViewArguments<'a> {
    project_path: &'a str,
    output_path: &'a str,
    layout_path: Option<&'a str>,
}

fn parse_view_arguments(args: &[String]) -> Option<ViewArguments<'_>> {
    if args.len() < 3 || args[0] != "--export" {
        return None;
    }
    let mut layout_path = None;
    let mut options = args[3..].iter();
    while let Some(option) = options.next() {
        if option != "--layout" || layout_path.is_some() {
            return None;
        }
        layout_path = Some(options.next()?.as_str());
    }
    Some(ViewArguments {
        project_path: &args[1],
        output_path: &args[2],
        layout_path,
    })
}

fn run_view(args: Vec<String>) -> ExitCode {
    if args.first().is_some_and(|argument| argument == "--export") {
        return run_view_export(args);
    }
    let project_path = match args.as_slice() {
        [] => ".",
        [path] if !path.starts_with('-') => path,
        _ => {
            eprintln!("usage: al view [PATH] | al view --export PATH OUTPUT [--layout FILE]");
            return ExitCode::from(2);
        }
    };
    match view_server::serve(Path::new(project_path)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn run_view_export(args: Vec<String>) -> ExitCode {
    let Some(arguments) = parse_view_arguments(&args) else {
        eprintln!("usage: al view --export PATH OUTPUT [--layout FILE]");
        return ExitCode::from(2);
    };
    match export_view(&arguments) {
        Ok(module_count) => {
            println!(
                "exported {module_count} module(s) to {}",
                arguments.output_path
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn export_view(arguments: &ViewArguments<'_>) -> Result<usize, String> {
    let project = al_core::load_project(Path::new(arguments.project_path))
        .map_err(|error| error.to_string())?;
    let notes = al_hum::load_notes(&project).map_err(|error| error.to_string())?;
    let snapshot = al_core::project_snapshot(&project)
        .map_err(|error| format!("cannot build view snapshot: {error}"))?;
    let layout = load_presentation_layout(arguments.layout_path)?;
    let page = al_view::render_with_layout(&project, &snapshot, &notes, &layout);
    std::fs::write(arguments.output_path, page)
        .map_err(|error| format!("cannot export view: {error}"))?;
    Ok(project.modules.len())
}

fn load_presentation_layout(path: Option<&str>) -> Result<al_view::PresentationLayout, String> {
    let Some(path) = path else {
        return Ok(al_view::PresentationLayout::default());
    };
    let source = std::fs::read_to_string(path)
        .map_err(|error| format!("cannot read presentation layout {path:?}: {error}"))?;
    al_view::PresentationLayout::parse_json(&source)
        .map_err(|error| format!("invalid presentation layout {path:?}: {error}"))
}

fn run_revisions(args: Vec<String>) -> ExitCode {
    let mut json = false;
    let mut path = ".".to_string();
    for arg in args {
        if arg == "--json" {
            json = true;
        } else if !arg.starts_with("--") {
            path = arg;
        } else {
            eprintln!("unknown option {arg:?}");
            return ExitCode::from(2);
        }
    }
    let project = match al_core::load_project(Path::new(&path)) {
        Ok(project) => project,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let revisions = project
        .modules
        .keys()
        .map(|name| {
            (
                name.clone(),
                al_core::project_semantic_revision(&project, name)
                    .expect("loaded module has a project revision"),
            )
        })
        .collect::<std::collections::BTreeMap<_, _>>();
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({"schema":1,"revisions":revisions}))
                .unwrap()
        );
    } else {
        for (name, revision) in &revisions {
            println!("{name} {revision}");
        }
    }
    ExitCode::SUCCESS
}

fn callable_signature<'a>(
    project: &'a al_core::Project,
    symbol: &str,
) -> Option<&'a al_core::Signature> {
    let (module_path, name) = symbol.rsplit_once("::")?;
    project.modules.get(module_path).and_then(|module| {
        module
            .functions
            .iter()
            .chain(&module.external)
            .find(|signature| signature.name == name)
    })
}

fn canonical_signature_types(
    snapshot: &al_core::ProjectSnapshot,
    symbol: &str,
) -> Option<Vec<String>> {
    let address = match snapshot.symbol_index.get(symbol)? {
        al_core::DeclarationAddress::Function(address)
        | al_core::DeclarationAddress::External(address) => address,
        al_core::DeclarationAddress::Type(_) => return None,
    };
    let signature = &snapshot.functions.get(address)?.signature;
    let owner = al_core::PortOwner::Function(address.clone());
    let mut types = (0..signature.arg_types.len())
        .map(|index| {
            snapshot
                .ports
                .get(&al_core::PortAddress {
                    owner: owner.clone(),
                    kind: al_core::PortKind::Parameter(index),
                })?
                .type_name
                .clone()
        })
        .collect::<Option<Vec<_>>>()?;
    types.push(
        snapshot
            .ports
            .get(&al_core::PortAddress {
                owner,
                kind: al_core::PortKind::Return,
            })?
            .type_name
            .clone()?,
    );
    Some(types)
}

fn signatures_compatible(
    project: &al_core::Project,
    snapshot: &al_core::ProjectSnapshot,
    old_symbol: &str,
    new_symbol: &str,
) -> bool {
    let (Some(old), Some(new)) = (
        callable_signature(project, old_symbol),
        callable_signature(project, new_symbol),
    ) else {
        return false;
    };
    let (Some(old_types), Some(new_types)) = (
        canonical_signature_types(snapshot, old_symbol),
        canonical_signature_types(snapshot, new_symbol),
    ) else {
        return false;
    };
    let mut old_effects = old.effects.clone();
    let mut new_effects = new.effects.clone();
    old_effects.sort();
    new_effects.sort();
    old_types == new_types
        && old.pure == new.pure
        && old_effects == new_effects
        && old.behavior == new.behavior
}

fn callable_contracts(project: &al_core::Project, symbol: &str) -> Vec<(String, String)> {
    let Some((module_path, name)) = symbol.rsplit_once("::") else {
        return Vec::new();
    };
    project
        .modules
        .get(module_path)
        .into_iter()
        .flat_map(|module| &module.contracts)
        .filter(|contract| contract.owner == name)
        .map(|contract| {
            let kind = match contract.kind {
                al_core::ContractKind::Requires => "requires",
                al_core::ContractKind::Ensures => "ensures",
            };
            (kind.to_owned(), contract.expression.clone())
        })
        .collect()
}

fn affected_domain_names(
    snapshot: &al_core::ProjectSnapshot,
    sites: &[al_core::CallSite],
) -> std::collections::BTreeSet<&'static str> {
    sites
        .iter()
        .filter_map(|site| {
            let address = al_core::RegionAddress {
                function: al_core::FunctionAddress {
                    module_path: site.module.clone(),
                    function: site.function.clone(),
                },
            };
            snapshot
                .execution
                .regions
                .get(&address)
                .map(|region| match region.domain {
                    al_core::ExecutionDomain::Compute => "compute",
                    al_core::ExecutionDomain::Relational => "relational",
                })
        })
        .collect()
}

fn affected_module_names(
    symbols: &[String],
    changed: &std::collections::BTreeSet<String>,
) -> std::collections::BTreeSet<String> {
    symbols
        .iter()
        .filter_map(|symbol| {
            symbol
                .rsplit_once("::")
                .map(|(module, _)| module.to_owned())
        })
        .chain(changed.iter().cloned())
        .collect()
}

fn revision_map(
    project: &al_core::Project,
    modules: &std::collections::BTreeSet<String>,
) -> std::collections::BTreeMap<String, String> {
    modules
        .iter()
        .filter(|name| project.modules.contains_key(*name))
        .map(|name| {
            (
                name.clone(),
                al_core::project_semantic_revision(project, name)
                    .expect("known module has a project revision"),
            )
        })
        .collect()
}

fn rewrite_references(
    source: &str,
    references: &[al_core::SymbolReference],
    old: &str,
    new: &str,
) -> Result<String, String> {
    let mut spans = references
        .iter()
        .filter(|reference| reference.path == old)
        .map(|reference| reference.source_span.clone())
        .collect::<Vec<_>>();
    spans.sort_by_key(|span| std::cmp::Reverse(span.byte_start));
    let mut rewritten = source.to_owned();
    for span in spans {
        if rewritten.get(span.byte_start..span.byte_end) != Some(old) {
            return Err(format!("reference span changed while staging {old}"));
        }
        rewritten.replace_range(span.byte_start..span.byte_end, new);
    }
    Ok(rewritten)
}

fn copy_staged_file(source: &Path, root: &Path, destination: &Path) -> Result<(), String> {
    let relative = source
        .strip_prefix(root)
        .map_err(|_| format!("project file {} escapes its root", source.display()))?;
    let target = destination.join(relative);
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    std::fs::copy(source, target).map_err(|error| error.to_string())?;
    Ok(())
}

fn copy_human_sidecar(source_module: &Path, staged_module: &Path) -> Result<(), String> {
    let sidecar = source_module.with_extension("hum");
    let metadata = match std::fs::symlink_metadata(&sidecar) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.to_string()),
    };
    if !metadata.file_type().is_file() {
        return Err(format!(
            "note sidecar {} is not a regular file",
            sidecar.display()
        ));
    }
    let staged_sidecar = staged_module.with_extension("hum");
    std::fs::copy(sidecar, staged_sidecar).map_err(|error| error.to_string())?;
    Ok(())
}

fn validate_project_notes(project: &al_core::Project) -> Result<Vec<String>, String> {
    let notes = al_hum::load_notes(project).map_err(|error| error.to_string())?;
    Ok(al_hum::validate_notes(project, &notes))
}

struct StagedCandidate {
    _directory: tempfile::TempDir,
    project: al_core::Project,
    changed_modules: std::collections::BTreeSet<String>,
    notes: Result<Vec<String>, String>,
}

fn stage_candidate(context: &CandidateContext<'_>) -> Result<StagedCandidate, String> {
    let staging = tempfile::tempdir().map_err(|error| error.to_string())?;
    if is_single_module_path(Path::new(context.request.path)) {
        return stage_single_module_candidate(context, staging);
    }
    stage_manifest_project(context, staging)
}

fn is_single_module_path(path: &Path) -> bool {
    path.is_file() && path.extension().is_some_and(|extension| extension == "al")
}

fn stage_single_module_candidate(
    context: &CandidateContext<'_>,
    staging: tempfile::TempDir,
) -> Result<StagedCandidate, String> {
    let module = context
        .project
        .modules
        .values()
        .next()
        .ok_or("project has no module")?;
    let target = stage_single_module_source(context, module, staging.path())?;
    let candidate = al_core::load_project_incremental(&target, context.base_snapshot)
        .map_err(|error| error.to_string())?;
    let note_report = validate_project_notes(&candidate);
    Ok(StagedCandidate {
        _directory: staging,
        project: candidate,
        changed_modules: std::collections::BTreeSet::from([module.name.clone()]),
        notes: note_report,
    })
}

fn stage_single_module_source(
    context: &CandidateContext<'_>,
    module: &al_core::Module,
    staging_root: &Path,
) -> Result<std::path::PathBuf, String> {
    let source = std::fs::read_to_string(&module.path).map_err(|error| error.to_string())?;
    let rewritten = rewrite_references(
        &source,
        &module.references,
        context.request.old,
        context.request.new,
    )?;
    let target = staging_root.join(module.path.file_name().ok_or("source has no file name")?);
    std::fs::write(&target, rewritten).map_err(|error| error.to_string())?;
    copy_human_sidecar(&module.path, &target)?;
    Ok(target)
}

fn stage_manifest_project(
    context: &CandidateContext<'_>,
    staging: tempfile::TempDir,
) -> Result<StagedCandidate, String> {
    let root = prepare_manifest_staging(Path::new(context.request.path), staging.path())?;
    let changed_modules = stage_manifest_modules(context, &root, staging.path())?;
    for resource in &context.project.resources {
        copy_staged_file(resource, &root, staging.path())?;
    }
    let candidate = al_core::load_project_incremental(staging.path(), context.base_snapshot)
        .map_err(|error| error.to_string())?;
    let notes = validate_project_notes(&candidate);
    Ok(StagedCandidate {
        _directory: staging,
        project: candidate,
        changed_modules,
        notes,
    })
}

fn prepare_manifest_staging(
    project_path: &Path,
    staging_root: &Path,
) -> Result<std::path::PathBuf, String> {
    let manifest_path = manifest_path_for(project_path);
    let root = manifest_path
        .parent()
        .ok_or("manifest has no parent")?
        .canonicalize()
        .map_err(|error| error.to_string())?;
    let manifest = std::fs::read_to_string(&manifest_path).map_err(|error| error.to_string())?;
    copy_declared_source_roots(&root, staging_root)?;
    std::fs::write(staging_root.join("AgentLang.toml"), manifest)
        .map_err(|error| error.to_string())?;
    Ok(root)
}

fn manifest_path_for(project_path: &Path) -> std::path::PathBuf {
    if project_path.is_dir() {
        project_path.join("AgentLang.toml")
    } else {
        project_path.to_path_buf()
    }
}

fn stage_manifest_modules(
    context: &CandidateContext<'_>,
    root: &Path,
    staging_root: &Path,
) -> Result<std::collections::BTreeSet<String>, String> {
    let mut changed_modules = std::collections::BTreeSet::new();
    for module in context.project.modules.values() {
        stage_manifest_module(context, module, root, staging_root)?;
        if module
            .references
            .iter()
            .any(|reference| reference.path == context.request.old)
        {
            changed_modules.insert(module.name.clone());
        }
    }
    Ok(changed_modules)
}

fn stage_manifest_module(
    context: &CandidateContext<'_>,
    module: &al_core::Module,
    root: &Path,
    staging_root: &Path,
) -> Result<(), String> {
    let source = std::fs::read_to_string(&module.path).map_err(|error| error.to_string())?;
    let rewritten = rewrite_references(
        &source,
        &module.references,
        context.request.old,
        context.request.new,
    )?;
    let relative = module
        .path
        .strip_prefix(root)
        .map_err(|error| error.to_string())?;
    let destination = staging_root.join(relative);
    if let Some(parent) = destination.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    std::fs::write(&destination, rewritten).map_err(|error| error.to_string())?;
    copy_human_sidecar(&module.path, &destination)
}

fn persist_candidate_stage(
    context: &StageContext<'_>,
    candidate: &al_core::Project,
    candidate_revision: &str,
    protected_changes: &[String],
) -> Result<String, String> {
    let root = project_root(Path::new(context.path))?;
    ensure_manifest_project(&root)?;
    let files = collect_staged_files(&root, context.project, candidate)?;
    ensure_staged_files(&files)?;
    let stage_id = next_stage_id()?;
    patch_transaction::create_stage(
        &root,
        patch_transaction::StageRequest {
            stage_id: &stage_id,
            base_revision: context.base_revision,
            candidate_revision,
            protected_changes,
            files: &files,
        },
    )?;
    Ok(stage_id)
}

fn ensure_manifest_project(root: &Path) -> Result<(), String> {
    if root.join("AgentLang.toml").is_file() {
        return Ok(());
    }
    Err("persistent staging requires an AgentLang.toml project".into())
}

fn ensure_staged_files(files: &[patch_transaction::StagedFile]) -> Result<(), String> {
    if files.is_empty() {
        return Err("candidate contains no source changes".into());
    }
    Ok(())
}

fn next_stage_id() -> Result<String, String> {
    let elapsed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|error| error.to_string())?;
    Ok(format!("patch-{:x}", elapsed.as_nanos()))
}

fn project_root(path: &Path) -> Result<std::path::PathBuf, String> {
    let resolved = path.canonicalize().map_err(|error| error.to_string())?;
    if resolved.is_file() {
        resolved
            .parent()
            .map(Path::to_path_buf)
            .ok_or_else(|| "project file has no parent".into())
    } else if resolved.is_dir() {
        Ok(resolved)
    } else {
        Err("project path is neither a file nor a directory".into())
    }
}

fn collect_staged_files(
    root: &Path,
    project: &al_core::Project,
    candidate: &al_core::Project,
) -> Result<Vec<patch_transaction::StagedFile>, String> {
    project
        .modules
        .iter()
        .map(|(name, module)| {
            let candidate_module = candidate
                .modules
                .get(name)
                .ok_or_else(|| format!("candidate dropped module {name}"))?;
            let before =
                std::fs::read_to_string(&module.path).map_err(|error| error.to_string())?;
            let after = std::fs::read_to_string(&candidate_module.path)
                .map_err(|error| error.to_string())?;
            if before == after {
                return Ok(None);
            }
            let relative = module.path.strip_prefix(root).map_err(|_| {
                format!("module {} escapes the project root", module.path.display())
            })?;
            Ok(Some(patch_transaction::StagedFile {
                path: relative.to_string_lossy().into_owned(),
                before,
                after,
            }))
        })
        .filter_map(Result::transpose)
        .collect()
}

fn validate_persisted_candidate(
    root: &Path,
    stage_id: &str,
    project: &al_core::Project,
) -> Result<(), String> {
    let (expected_revision, files) = patch_transaction::staged_candidate(root, stage_id)?;
    let staging = tempfile::tempdir().map_err(|error| error.to_string())?;
    copy_project_inputs(root, project, staging.path())?;
    write_candidate_overlays(staging.path(), &files)?;
    let candidate = al_core::load_project(staging.path()).map_err(|error| error.to_string())?;
    let actual_revision = al_core::project_snapshot(&candidate)
        .map_err(|error| error.to_string())?
        .revision;
    if actual_revision != expected_revision {
        return Err(format!(
            "staged revision mismatch: expected {expected_revision}, found {actual_revision}"
        ));
    }
    Ok(())
}

fn copy_project_inputs(
    root: &Path,
    project: &al_core::Project,
    destination: &Path,
) -> Result<(), String> {
    std::fs::copy(
        root.join("AgentLang.toml"),
        destination.join("AgentLang.toml"),
    )
    .map_err(|error| error.to_string())?;
    copy_declared_source_roots(root, destination)?;
    for module in project.modules.values() {
        copy_staged_file(&module.path, root, destination)?;
        let staged_module = destination.join(
            module
                .path
                .strip_prefix(root)
                .map_err(|error| error.to_string())?,
        );
        copy_human_sidecar(&module.path, &staged_module)?;
    }
    for resource in &project.resources {
        copy_staged_file(resource, root, destination)?;
    }
    Ok(())
}

fn copy_declared_source_roots(root: &Path, destination: &Path) -> Result<(), String> {
    let manifest =
        std::fs::read_to_string(root.join("AgentLang.toml")).map_err(|error| error.to_string())?;
    for source in declared_source_roots(&manifest)? {
        std::fs::create_dir_all(destination.join(source)).map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn declared_source_roots(manifest: &str) -> Result<Vec<std::path::PathBuf>, String> {
    let value: toml::Value = toml::from_str(manifest).map_err(|error| error.to_string())?;
    let sources = value
        .get("project")
        .and_then(|project| project.get("sources"))
        .and_then(toml::Value::as_array)
        .ok_or_else(|| "manifest project.sources must be an array".to_string())?;
    sources.iter().map(declared_source_path).collect()
}

fn declared_source_path(value: &toml::Value) -> Result<std::path::PathBuf, String> {
    let source = value
        .as_str()
        .ok_or_else(|| "manifest source root must be a string".to_string())?;
    let path = std::path::PathBuf::from(source);
    if path.components().next().is_none()
        || path
            .components()
            .any(|part| !matches!(part, std::path::Component::Normal(_)))
    {
        return Err(format!("unsafe source root {source:?}"));
    }
    Ok(path)
}

fn write_candidate_overlays(
    root: &Path,
    files: &[patch_transaction::StagedFile],
) -> Result<(), String> {
    for file in files {
        let relative = Path::new(&file.path);
        if relative
            .components()
            .any(|part| !matches!(part, std::path::Component::Normal(_)))
        {
            return Err(format!("unsafe staged path {:?}", file.path));
        }
        let target = root.join(relative);
        std::fs::write(target, &file.after).map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn run_publish(path: &Path, stage_id: &str, json: bool, allow_protected: bool) -> ExitCode {
    let project = match al_core::load_project(path) {
        Ok(project) => project,
        Err(error) => return print_patch_error(json, error.to_string()),
    };
    let snapshot = match al_core::project_snapshot(&project) {
        Ok(snapshot) => snapshot,
        Err(error) => return print_patch_error(json, error.to_string()),
    };
    let root = match project_root(path) {
        Ok(root) => root,
        Err(error) => return print_patch_error(json, error),
    };
    if let Err(error) = validate_persisted_candidate(&root, stage_id, &project) {
        return print_patch_error(json, format!("candidate validation failed: {error}"));
    }
    match patch_transaction::publish(&root, stage_id, &snapshot.revision, allow_protected, None) {
        Ok(()) => {
            if json {
                println!(
                    "{}",
                    serde_json::json!({"schema":1,"published":true,"stage_id":stage_id})
                );
            } else {
                println!("published staged patch {stage_id}");
            }
            ExitCode::SUCCESS
        }
        Err(error) => print_patch_error(json, error),
    }
}

fn run_recovery(path: &Path, json: bool) -> ExitCode {
    let root = match project_root(path) {
        Ok(root) => root,
        Err(error) => return print_patch_error(json, error),
    };
    match patch_transaction::recover(&root, None) {
        Ok(()) => {
            if json {
                println!("{}", serde_json::json!({"schema":1,"recovered":true}));
            } else {
                println!("recovered pending patch publication");
            }
            ExitCode::SUCCESS
        }
        Err(error) => print_patch_error(json, error),
    }
}

fn print_patch_error(json: bool, error: String) -> ExitCode {
    if json {
        println!(
            "{}",
            serde_json::json!({"schema":1,"valid":false,"error":error})
        );
    } else {
        eprintln!("{error}");
    }
    ExitCode::FAILURE
}

#[derive(Clone, Copy)]
enum PatchOutput {
    Human,
    Json,
}

struct PatchRequest {
    path: String,
    old: String,
    new: String,
    base_revision: Option<String>,
    dry_run: bool,
    stage_requested: bool,
    output: PatchOutput,
}

struct SourceEditRequest {
    path: String,
    edits_path: String,
    base_revision: Option<String>,
    stage_requested: bool,
    json: bool,
}

struct SourceEdit {
    path: String,
    old: String,
    new: String,
}

struct SourceEditContext {
    project: al_core::Project,
    snapshot: al_core::ProjectSnapshot,
    root: std::path::PathBuf,
}

struct StageContext<'a> {
    path: &'a str,
    project: &'a al_core::Project,
    base_revision: &'a str,
}

struct PatchReport {
    json: serde_json::Value,
    valid: bool,
    stage_id: Option<String>,
}

struct PatchContext {
    project: al_core::Project,
    snapshot: al_core::ProjectSnapshot,
    sites: Vec<al_core::CallSite>,
    affected: Vec<String>,
}

struct CandidateEvaluation {
    error: Option<String>,
    candidate_valid: bool,
    candidate_revision: Option<String>,
    changed_modules: std::collections::BTreeSet<String>,
    base_revisions: std::collections::BTreeMap<String, String>,
    candidate_revisions: std::collections::BTreeMap<String, String>,
    notes: Result<Vec<String>, String>,
    protected_changes: Vec<String>,
    stage_id: Option<String>,
}

impl CandidateEvaluation {
    fn new(error: Option<String>) -> Self {
        Self {
            error,
            candidate_valid: false,
            candidate_revision: None,
            changed_modules: std::collections::BTreeSet::new(),
            base_revisions: std::collections::BTreeMap::new(),
            candidate_revisions: std::collections::BTreeMap::new(),
            notes: Ok(Vec::new()),
            protected_changes: Vec::new(),
            stage_id: None,
        }
    }
}

struct CandidateRequest<'a> {
    path: &'a str,
    old: &'a str,
    new: &'a str,
    stage_requested: bool,
}

struct CandidateContext<'a> {
    request: CandidateRequest<'a>,
    project: &'a al_core::Project,
    base_snapshot: &'a al_core::ProjectSnapshot,
    base_revision: &'a str,
    affected: &'a [String],
}

fn evaluate_candidate(context: CandidateContext<'_>, error: Option<String>) -> CandidateEvaluation {
    match error {
        Some(message) => CandidateEvaluation::new(Some(message)),
        None => evaluate_valid_candidate(&context),
    }
}

fn evaluate_valid_candidate(context: &CandidateContext<'_>) -> CandidateEvaluation {
    match prepare_staged_candidate(context) {
        Ok(staged) => evaluate_staged_candidate(context, staged),
        Err(message) => CandidateEvaluation::new(Some(message)),
    }
}

fn prepare_staged_candidate(context: &CandidateContext<'_>) -> Result<StagedCandidate, String> {
    stage_candidate(context).map_err(|message| format!("candidate validation failed: {message}"))
}

fn evaluate_staged_candidate(
    context: &CandidateContext<'_>,
    staged: StagedCandidate,
) -> CandidateEvaluation {
    let notes = staged.notes.clone();
    match al_core::project_snapshot(&staged.project) {
        Ok(snapshot) => record_staged_candidate(context, staged, snapshot),
        Err(message) => evaluation_error(format!("candidate snapshot failed: {message}"), notes),
    }
}

fn record_staged_candidate(
    context: &CandidateContext<'_>,
    staged: StagedCandidate,
    snapshot: al_core::ProjectSnapshot,
) -> CandidateEvaluation {
    let (base_revisions, candidate_revisions) = candidate_revision_maps(context, &staged);
    let protected_changes = staged_protected_changes(context, &staged, &snapshot);
    let (stage_id, error) =
        stage_persistence_state(context, &staged, &snapshot.revision, &protected_changes);
    CandidateEvaluation {
        error,
        candidate_valid: true,
        candidate_revision: Some(snapshot.revision),
        changed_modules: staged.changed_modules,
        base_revisions,
        candidate_revisions,
        notes: staged.notes,
        protected_changes,
        stage_id,
    }
}

fn candidate_revision_maps(
    context: &CandidateContext<'_>,
    staged: &StagedCandidate,
) -> (
    std::collections::BTreeMap<String, String>,
    std::collections::BTreeMap<String, String>,
) {
    let scope = affected_module_names(context.affected, &staged.changed_modules);
    (
        revision_map(context.project, &scope),
        revision_map(&staged.project, &scope),
    )
}

fn stage_persistence_state(
    context: &CandidateContext<'_>,
    staged: &StagedCandidate,
    candidate_revision: &str,
    protected_changes: &[String],
) -> (Option<String>, Option<String>) {
    match persist_stage_if_requested(
        context,
        &staged.project,
        candidate_revision,
        protected_changes,
    ) {
        Ok(stage_id) => (stage_id, None),
        Err(message) => (None, Some(message)),
    }
}

fn persist_stage_if_requested(
    context: &CandidateContext<'_>,
    candidate: &al_core::Project,
    candidate_revision: &str,
    protected_changes: &[String],
) -> Result<Option<String>, String> {
    if !context.request.stage_requested {
        return Ok(None);
    }
    let stage_context = StageContext {
        path: context.request.path,
        project: context.project,
        base_revision: context.base_revision,
    };
    persist_candidate_stage(
        &stage_context,
        candidate,
        candidate_revision,
        protected_changes,
    )
    .map(Some)
}

fn staged_protected_changes(
    context: &CandidateContext<'_>,
    staged: &StagedCandidate,
    candidate_snapshot: &al_core::ProjectSnapshot,
) -> Vec<String> {
    let notes_changed = validate_project_notes(context.project) != staged.notes;
    patch_changes::protected_changes(context.base_snapshot, candidate_snapshot, notes_changed)
}

fn evaluation_error(message: String, notes: Result<Vec<String>, String>) -> CandidateEvaluation {
    let mut evaluation = CandidateEvaluation::new(Some(message));
    evaluation.notes = notes;
    evaluation
}

fn load_patch_context(path: &str, target: &str) -> Result<PatchContext, String> {
    let project = al_core::load_project(Path::new(path)).map_err(|error| error.to_string())?;
    let snapshot = al_core::project_snapshot(&project)
        .map_err(|error| format!("cannot create base snapshot: {error}"))?;
    Ok(PatchContext {
        sites: al_core::callers(&project, target),
        affected: al_core::impact(&project, target),
        project,
        snapshot,
    })
}

fn patch_request_error(request: &PatchRequest, context: &PatchContext) -> Option<String> {
    stale_base_error(request, context).or_else(|| incompatible_replacement_error(request, context))
}

fn stale_base_error(request: &PatchRequest, context: &PatchContext) -> Option<String> {
    let expected = request.base_revision.as_ref()?;
    (expected != &context.snapshot.revision).then(|| {
        format!(
            "stale base snapshot: expected {expected}, loaded {}",
            context.snapshot.revision
        )
    })
}

fn incompatible_replacement_error(
    request: &PatchRequest,
    context: &PatchContext,
) -> Option<String> {
    unresolved_replacement_error(request, context)
        .or_else(|| incompatible_signature_error(request, context))
        .or_else(|| incompatible_contract_error(request, context))
}

fn unresolved_replacement_error(request: &PatchRequest, context: &PatchContext) -> Option<String> {
    if callable_signature(&context.project, &request.old).is_none() {
        return Some(format!("target symbol {} does not resolve", request.old));
    }
    callable_signature(&context.project, &request.new)
        .is_none()
        .then(|| format!("replacement symbol {} does not resolve", request.new))
}

fn incompatible_signature_error(request: &PatchRequest, context: &PatchContext) -> Option<String> {
    (!signatures_compatible(
        &context.project,
        &context.snapshot,
        &request.old,
        &request.new,
    ))
    .then(|| {
        format!(
            "replacement {} has an incompatible callable signature",
            request.new
        )
    })
}

fn incompatible_contract_error(request: &PatchRequest, context: &PatchContext) -> Option<String> {
    let previous = callable_contracts(&context.project, &request.old);
    let replacement = callable_contracts(&context.project, &request.new);
    (previous != replacement)
        .then(|| format!("replacement {} has incompatible contracts", request.new))
}

enum PatchCommand {
    Rewrite(PatchRequest),
    SourceEdits(SourceEditRequest),
    Publish {
        path: String,
        stage_id: String,
        json: bool,
        allow_protected: bool,
    },
    Recover {
        path: String,
        json: bool,
    },
}

enum PatchParseError {
    UnknownOption(String),
    ConflictingOperations,
    MissingArguments,
}

struct PatchParseState {
    path: String,
    old: Option<String>,
    new: Option<String>,
    edits_path: Option<String>,
    base_revision: Option<String>,
    json: bool,
    dry_run: bool,
    stage_requested: bool,
    publish_id: Option<String>,
    recover_requested: bool,
    allow_protected: bool,
}

impl Default for PatchParseState {
    fn default() -> Self {
        Self {
            path: ".".to_string(),
            old: None,
            new: None,
            edits_path: None,
            base_revision: None,
            json: false,
            dry_run: false,
            stage_requested: false,
            publish_id: None,
            recover_requested: false,
            allow_protected: false,
        }
    }
}

fn parse_patch_command(args: &[String]) -> Result<PatchCommand, PatchParseError> {
    let mut state = PatchParseState::default();
    let mut index = 0;
    while index < args.len() {
        let (next_index, parsed_state) = parse_patch_option(args, index, state)?;
        index = next_index;
        state = parsed_state;
    }
    build_patch_command(state)
}

fn parse_patch_option(
    args: &[String],
    index: usize,
    state: PatchParseState,
) -> Result<(usize, PatchParseState), PatchParseError> {
    let flag = args[index].as_str();
    let parsed_state = apply_patch_option(args, index, state)?;
    let next_index = index + if option_takes_value(flag) { 2 } else { 1 };
    Ok((next_index, parsed_state))
}

fn apply_patch_option(
    args: &[String],
    index: usize,
    mut state: PatchParseState,
) -> Result<PatchParseState, PatchParseError> {
    match args[index].as_str() {
        "--json" => state.json = true,
        "--dry-run" => state.dry_run = true,
        "--stage" => state.stage_requested = true,
        "--recover" => state.recover_requested = true,
        "--allow-protected" => state.allow_protected = true,
        "--publish" => state.publish_id = Some(required_option_value(args, index)?),
        "--base-revision" => state.base_revision = Some(required_option_value(args, index)?),
        "--old" => state.old = Some(required_option_value(args, index)?),
        "--new" => state.new = Some(required_option_value(args, index)?),
        "--edits" => state.edits_path = Some(required_option_value(args, index)?),
        value if !value.starts_with("--") => state.path = value.to_string(),
        value => return Err(PatchParseError::UnknownOption(value.to_string())),
    }
    Ok(state)
}

fn required_option_value(args: &[String], index: usize) -> Result<String, PatchParseError> {
    args.get(index + 1)
        .cloned()
        .ok_or_else(|| PatchParseError::UnknownOption(args[index].clone()))
}

fn option_takes_value(flag: &str) -> bool {
    matches!(
        flag,
        "--publish" | "--base-revision" | "--old" | "--new" | "--edits"
    )
}

fn build_patch_command(state: PatchParseState) -> Result<PatchCommand, PatchParseError> {
    if patch_operations_conflict(&state) {
        return Err(PatchParseError::ConflictingOperations);
    }
    if let Some(stage_id) = state.publish_id.clone() {
        return Ok(publish_command(state, stage_id));
    }
    if state.recover_requested {
        return Ok(PatchCommand::Recover {
            path: state.path,
            json: state.json,
        });
    }
    if let Some(edits_path) = state.edits_path.clone() {
        return build_source_edit_command(state, edits_path);
    }
    build_rewrite_command(state)
}

fn publish_command(state: PatchParseState, stage_id: String) -> PatchCommand {
    PatchCommand::Publish {
        path: state.path,
        stage_id,
        json: state.json,
        allow_protected: state.allow_protected,
    }
}

fn patch_operations_conflict(state: &PatchParseState) -> bool {
    (state.publish_id.is_some() && state.recover_requested)
        || (state.dry_run && state.stage_requested)
        || (state.edits_path.is_some() && (state.old.is_some() || state.new.is_some()))
        || (state.edits_path.is_some() && (state.publish_id.is_some() || state.recover_requested))
}

fn build_source_edit_command(
    state: PatchParseState,
    edits_path: String,
) -> Result<PatchCommand, PatchParseError> {
    if !state.dry_run && !state.stage_requested {
        return Err(PatchParseError::MissingArguments);
    }
    Ok(PatchCommand::SourceEdits(SourceEditRequest {
        path: state.path,
        edits_path,
        base_revision: state.base_revision,
        stage_requested: state.stage_requested,
        json: state.json,
    }))
}

fn build_rewrite_command(state: PatchParseState) -> Result<PatchCommand, PatchParseError> {
    if !state.dry_run && !state.stage_requested {
        return Err(PatchParseError::MissingArguments);
    }
    let (old, new) = state
        .old
        .zip(state.new)
        .ok_or(PatchParseError::MissingArguments)?;
    Ok(PatchCommand::Rewrite(PatchRequest {
        path: state.path,
        old,
        new,
        base_revision: state.base_revision,
        dry_run: state.dry_run,
        stage_requested: state.stage_requested,
        output: if state.json {
            PatchOutput::Json
        } else {
            PatchOutput::Human
        },
    }))
}

fn run_patch(args: Vec<String>) -> ExitCode {
    match parse_patch_command(&args) {
        Ok(command) => execute_patch_command(command),
        Err(error) => report_patch_parse_error(error),
    }
}

fn execute_patch_command(command: PatchCommand) -> ExitCode {
    match command {
        PatchCommand::Rewrite(request) => run_patch_request(request),
        PatchCommand::SourceEdits(request) => run_source_edit_request(request),
        PatchCommand::Publish {
            path,
            stage_id,
            json,
            allow_protected,
        } => run_publish(Path::new(&path), &stage_id, json, allow_protected),
        PatchCommand::Recover { path, json } => run_recovery(Path::new(&path), json),
    }
}

fn report_patch_parse_error(error: PatchParseError) -> ExitCode {
    match error {
        PatchParseError::UnknownOption(option) => {
            eprintln!("unknown option {option:?}");
            print!("{HELP}");
            ExitCode::from(2)
        }
        PatchParseError::ConflictingOperations => {
            eprintln!("patch accepts one operation at a time");
            ExitCode::from(2)
        }
        PatchParseError::MissingArguments => {
            eprintln!(
                "usage: al patch --dry-run|--stage (--old OLD --new NEW | --edits EDITS.json) [--base-revision REV] [PATH]"
            );
            ExitCode::from(2)
        }
    }
}

fn patch_site_details(sites: &[al_core::CallSite]) -> Vec<serde_json::Value> {
    sites
        .iter()
        .map(|site| {
            serde_json::json!({
                "module": site.module,
                "function": site.function,
                "node": site.node,
                "line": site.line,
                "callback": site.callback
            })
        })
        .collect()
}

fn patch_change_summary(
    request: &PatchRequest,
    context: &PatchContext,
    evaluation: &CandidateEvaluation,
) -> serde_json::Value {
    serde_json::json!({
        "implementation": patch_implementation_summary(context, evaluation),
        "contracts": patch_contract_summary(request, context),
        "effects": patch_effect_summary(request, context),
        "notes": patch_note_summary(evaluation)
    })
}

fn patch_implementation_summary(
    context: &PatchContext,
    evaluation: &CandidateEvaluation,
) -> serde_json::Value {
    serde_json::json!({
        "references": patch_site_details(&context.sites),
        "modules": evaluation.changed_modules
    })
}

fn patch_contract_summary(request: &PatchRequest, context: &PatchContext) -> serde_json::Value {
    serde_json::json!({
        "target": callable_contracts(&context.project, &request.old),
        "replacement": callable_contracts(&context.project, &request.new)
    })
}

fn patch_effect_summary(request: &PatchRequest, context: &PatchContext) -> serde_json::Value {
    let target = callable_signature(&context.project, &request.old);
    let replacement = callable_signature(&context.project, &request.new);
    serde_json::json!({
        "target": target.map(|signature| &signature.effects),
        "replacement": replacement.map(|signature| &signature.effects)
    })
}

fn patch_note_summary(evaluation: &CandidateEvaluation) -> serde_json::Value {
    serde_json::json!({
        "rewritten": [],
        "warnings": evaluation.notes.as_ref().ok(),
        "error": evaluation.notes.as_ref().err()
            .map(|message| format!("invalid note: {message}"))
    })
}

fn build_patch_report(
    request: &PatchRequest,
    context: &PatchContext,
    evaluation: CandidateEvaluation,
) -> PatchReport {
    let valid = patch_candidate_is_valid(context, &evaluation);
    let stage_id = evaluation.stage_id.clone();
    let json = patch_report_json(request, context, &evaluation, valid);
    PatchReport {
        json,
        valid,
        stage_id,
    }
}

fn patch_candidate_is_valid(context: &PatchContext, evaluation: &CandidateEvaluation) -> bool {
    evaluation.error.is_none()
        && context
            .sites
            .iter()
            .all(|site| context.project.modules.contains_key(&site.module))
}

fn patch_report_json(
    request: &PatchRequest,
    context: &PatchContext,
    evaluation: &CandidateEvaluation,
    valid: bool,
) -> serde_json::Value {
    let mut response = patch_report_status(request, evaluation, valid);
    for section in [
        patch_report_scope(request, context),
        patch_report_revisions(context, evaluation),
    ] {
        let fields = response.as_object_mut().expect("patch report is an object");
        let section = section
            .as_object()
            .expect("patch report section is an object");
        fields.extend(
            section
                .iter()
                .map(|(key, value)| (key.clone(), value.clone())),
        );
    }
    response["changes"] = patch_change_summary(request, context, evaluation);
    response
}

fn patch_report_status(
    request: &PatchRequest,
    evaluation: &CandidateEvaluation,
    valid: bool,
) -> serde_json::Value {
    serde_json::json!({
        "schema": 1,
        "dry_run": request.dry_run,
        "staged": evaluation.stage_id.is_some(),
        "stage_id": evaluation.stage_id,
        "valid": valid,
        "candidate_valid": evaluation.candidate_valid,
        "protected_changes": evaluation.protected_changes,
        "error": evaluation.error
    })
}

fn patch_report_scope(request: &PatchRequest, context: &PatchContext) -> serde_json::Value {
    let dependents = context
        .affected
        .iter()
        .filter(|symbol| symbol.as_str() != request.old)
        .cloned()
        .collect::<Vec<_>>();
    serde_json::json!({
        "target": request.old,
        "replacement": request.new,
        "sites": patch_site_details(&context.sites),
        "affected": context.affected,
        "dependents": dependents,
        "affected_domains": affected_domain_names(&context.snapshot, &context.sites)
    })
}

fn patch_report_revisions(
    context: &PatchContext,
    evaluation: &CandidateEvaluation,
) -> serde_json::Value {
    serde_json::json!({
        "base_revision": context.snapshot.revision,
        "candidate_revision": evaluation.candidate_revision,
        "base_revisions": evaluation.base_revisions,
        "candidate_revisions": evaluation.candidate_revisions
    })
}

fn print_patch_report(
    request: &PatchRequest,
    context: &PatchContext,
    report: PatchReport,
) -> ExitCode {
    match request.output {
        PatchOutput::Json => println!("{}", serde_json::to_string_pretty(&report.json).unwrap()),
        PatchOutput::Human => print_human_patch_report(request, context, &report),
    }
    if report.valid {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn print_human_patch_report(request: &PatchRequest, context: &PatchContext, report: &PatchReport) {
    if let Some(identifier) = &report.stage_id {
        println!(
            "validated and staged patch {} -> {} as {identifier}; source files were not changed",
            request.old, request.new
        );
        return;
    }
    println!(
        "dry-run for {} -> {}: {} site(s), {} affected symbol(s); no files were changed",
        request.old,
        request.new,
        context.sites.len(),
        context.affected.len()
    );
    print_patch_sites(&context.sites);
}

fn print_patch_sites(sites: &[al_core::CallSite]) {
    for site in sites {
        println!(
            "  {}::{} @{} {}:{}",
            site.module,
            site.function,
            site.node,
            if site.callback { "callback" } else { "direct" },
            site.line
        );
    }
}

fn run_source_edit_request(request: SourceEditRequest) -> ExitCode {
    match evaluate_source_edits(&request) {
        Ok(report) => print_source_edit_report(&request, report),
        Err(error) => print_patch_error(request.json, error),
    }
}

fn evaluate_source_edits(request: &SourceEditRequest) -> Result<serde_json::Value, String> {
    let context = load_source_edit_context(request)?;
    let edits = parse_source_edits(Path::new(&request.edits_path))?;
    let staged = stage_source_edits(&context, &edits)?;
    build_source_edit_report(request, &context, staged, edits.len())
}

fn load_source_edit_context(request: &SourceEditRequest) -> Result<SourceEditContext, String> {
    let project =
        al_core::load_project(Path::new(&request.path)).map_err(|error| error.to_string())?;
    let snapshot = al_core::project_snapshot(&project).map_err(|error| error.to_string())?;
    validate_source_edit_base(request, &snapshot)?;
    let root = project_root(Path::new(&request.path))?;
    ensure_manifest_project(&root)?;
    Ok(SourceEditContext {
        project,
        snapshot,
        root,
    })
}

fn validate_source_edit_base(
    request: &SourceEditRequest,
    snapshot: &al_core::ProjectSnapshot,
) -> Result<(), String> {
    if request
        .base_revision
        .as_ref()
        .is_some_and(|base| base != &snapshot.revision)
    {
        return Err(
            "stale base snapshot: supplied revision does not match the loaded project".into(),
        );
    }
    Ok(())
}

fn stage_source_edits(
    context: &SourceEditContext,
    edits: &[SourceEdit],
) -> Result<StagedCandidate, String> {
    let staging = tempfile::tempdir().map_err(|error| error.to_string())?;
    copy_project_inputs(&context.root, &context.project, staging.path())?;
    let changed_modules =
        apply_source_edits(&context.project, &context.root, staging.path(), edits)?;
    let project = al_core::load_project_incremental(staging.path(), &context.snapshot)
        .map_err(|error| error.to_string())?;
    let notes = validate_project_notes(&project);
    Ok(StagedCandidate {
        _directory: staging,
        project,
        changed_modules,
        notes,
    })
}

fn parse_source_edits(path: &Path) -> Result<Vec<SourceEdit>, String> {
    let text = std::fs::read_to_string(path).map_err(|error| error.to_string())?;
    let document: serde_json::Value = serde_json::from_str(&text)
        .map_err(|error| format!("invalid source edit JSON: {error}"))?;
    if document.get("schema").and_then(serde_json::Value::as_u64) != Some(1) {
        return Err("source edit JSON requires schema 1".into());
    }
    let edits = document
        .get("edits")
        .and_then(serde_json::Value::as_array)
        .ok_or("source edit JSON requires an edits array")?;
    if edits.is_empty() {
        return Err("source edit JSON must contain at least one edit".into());
    }
    edits
        .iter()
        .enumerate()
        .map(|(index, edit)| parse_source_edit(edit, index))
        .collect()
}

fn parse_source_edit(value: &serde_json::Value, index: usize) -> Result<SourceEdit, String> {
    let field = |name| {
        value
            .get(name)
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| format!("source edit {index} requires string field {name:?}"))
    };
    Ok(SourceEdit {
        path: field("path")?.to_owned(),
        old: field("old")?.to_owned(),
        new: field("new")?.to_owned(),
    })
}

struct SourceEditBatch<'a> {
    project: &'a al_core::Project,
    root: &'a Path,
    staging_root: &'a Path,
    sources: std::collections::BTreeMap<std::path::PathBuf, String>,
    changed_modules: std::collections::BTreeSet<String>,
}

impl<'a> SourceEditBatch<'a> {
    fn new(project: &'a al_core::Project, root: &'a Path, staging_root: &'a Path) -> Self {
        Self {
            project,
            root,
            staging_root,
            sources: Default::default(),
            changed_modules: Default::default(),
        }
    }

    fn apply(&mut self, edit: &SourceEdit) -> Result<(), String> {
        if edit.old.is_empty() || edit.old == edit.new {
            return Err("source edit old text must be nonempty and differ from new text".into());
        }
        let (module, relative) = resolve_edit_target(self.project, self.root, &edit.path)?;
        let source = self.load_source(&relative)?;
        replace_unique_text(source, edit)?;
        self.changed_modules.insert(module.name.clone());
        Ok(())
    }

    fn load_source(&mut self, relative: &Path) -> Result<&mut String, String> {
        if !self.sources.contains_key(relative) {
            let source = std::fs::read_to_string(self.staging_root.join(relative))
                .map_err(|error| error.to_string())?;
            self.sources.insert(relative.to_path_buf(), source);
        }
        self.sources
            .get_mut(relative)
            .ok_or("staged source was not loaded".into())
    }

    fn write(self) -> Result<std::collections::BTreeSet<String>, String> {
        for (relative, source) in self.sources {
            std::fs::write(self.staging_root.join(relative), source)
                .map_err(|error| error.to_string())?;
        }
        Ok(self.changed_modules)
    }
}

fn apply_source_edits(
    project: &al_core::Project,
    root: &Path,
    staging_root: &Path,
    edits: &[SourceEdit],
) -> Result<std::collections::BTreeSet<String>, String> {
    let mut batch = SourceEditBatch::new(project, root, staging_root);
    for edit in edits {
        batch.apply(edit)?;
    }
    batch.write()
}

fn resolve_edit_target<'a>(
    project: &'a al_core::Project,
    root: &Path,
    requested: &str,
) -> Result<(&'a al_core::Module, std::path::PathBuf), String> {
    let relative = safe_edit_relative_path(requested)?;
    let target = canonical_edit_target(root, &relative, requested)?;
    let module = project
        .modules
        .values()
        .find(|module| module.path == target)
        .ok_or_else(|| format!("source edit target is not a declared module: {requested:?}"))?;
    let relative = target
        .strip_prefix(root)
        .map_err(|error| error.to_string())?
        .to_path_buf();
    Ok((module, relative))
}

fn safe_edit_relative_path(requested: &str) -> Result<std::path::PathBuf, String> {
    let relative = Path::new(requested);
    if relative.is_absolute()
        || !safe_relative_source(relative)
        || relative
            .extension()
            .is_none_or(|extension| extension != "al")
    {
        return Err(format!(
            "source edit path must be a safe relative .al file: {requested:?}"
        ));
    }
    Ok(relative.to_path_buf())
}

fn canonical_edit_target(
    root: &Path,
    relative: &Path,
    requested: &str,
) -> Result<std::path::PathBuf, String> {
    let mut target = root.to_path_buf();
    for component in relative.components() {
        target.push(component);
        let metadata = std::fs::symlink_metadata(&target).map_err(|error| error.to_string())?;
        if metadata.file_type().is_symlink() {
            return Err(format!("source edit path is a symlink: {requested:?}"));
        }
    }
    let target = target.canonicalize().map_err(|error| error.to_string())?;
    if !target.starts_with(root) {
        return Err(format!(
            "source edit path escapes the project: {requested:?}"
        ));
    }
    Ok(target)
}

fn safe_relative_source(path: &Path) -> bool {
    path.components()
        .all(|component| matches!(component, std::path::Component::Normal(_)))
}

fn replace_unique_text(source: &mut String, edit: &SourceEdit) -> Result<(), String> {
    let mut matches = source.match_indices(&edit.old);
    let Some((start, _)) = matches.next() else {
        return Err(format!("source edit text not found in {:?}", edit.path));
    };
    if matches.next().is_some() {
        return Err(format!("source edit text is ambiguous in {:?}", edit.path));
    }
    source.replace_range(start..start + edit.old.len(), &edit.new);
    Ok(())
}

struct SourceEditReport {
    base_revision: String,
    candidate_revision: String,
    stage_id: Option<String>,
    edit_count: usize,
    changed_modules: std::collections::BTreeSet<String>,
    protected_changes: Vec<String>,
    notes_changed: bool,
    notes: Result<Vec<String>, String>,
}

struct SourceEditMetadata {
    base_revision: String,
    snapshot: al_core::ProjectSnapshot,
    notes_changed: bool,
    protected_changes: Vec<String>,
}

fn source_edit_metadata(
    context: &SourceEditContext,
    staged: &StagedCandidate,
) -> Result<SourceEditMetadata, String> {
    let snapshot = al_core::project_snapshot(&staged.project).map_err(|error| error.to_string())?;
    let notes_changed = validate_project_notes(&context.project) != staged.notes;
    let protected_changes =
        patch_changes::protected_changes(&context.snapshot, &snapshot, notes_changed);
    Ok(SourceEditMetadata {
        base_revision: context.snapshot.revision.clone(),
        snapshot,
        notes_changed,
        protected_changes,
    })
}

impl SourceEditMetadata {
    fn into_report(
        self,
        staged: StagedCandidate,
        edit_count: usize,
        stage_id: Option<String>,
    ) -> SourceEditReport {
        SourceEditReport {
            base_revision: self.base_revision,
            candidate_revision: self.snapshot.revision,
            stage_id,
            edit_count,
            changed_modules: staged.changed_modules,
            protected_changes: self.protected_changes,
            notes_changed: self.notes_changed,
            notes: staged.notes,
        }
    }
}

fn build_source_edit_report(
    request: &SourceEditRequest,
    context: &SourceEditContext,
    staged: StagedCandidate,
    edit_count: usize,
) -> Result<serde_json::Value, String> {
    let metadata = source_edit_metadata(context, &staged)?;
    let stage = SourceEditStage::new(
        &staged.project,
        &metadata.snapshot.revision,
        &metadata.protected_changes,
    );
    let stage_id = source_edit_stage_id(request, context, stage)?;
    Ok(source_edit_report_json(
        metadata.into_report(staged, edit_count, stage_id),
    ))
}

struct SourceEditStage<'a> {
    candidate: &'a al_core::Project,
    candidate_revision: &'a str,
    protected_changes: &'a [String],
}

impl<'a> SourceEditStage<'a> {
    fn new(
        candidate: &'a al_core::Project,
        candidate_revision: &'a str,
        protected_changes: &'a [String],
    ) -> Self {
        Self {
            candidate,
            candidate_revision,
            protected_changes,
        }
    }
}

fn source_edit_stage_id(
    request: &SourceEditRequest,
    context: &SourceEditContext,
    candidate: SourceEditStage<'_>,
) -> Result<Option<String>, String> {
    if !request.stage_requested {
        return Ok(None);
    }
    let stage_context = StageContext {
        path: &request.path,
        project: &context.project,
        base_revision: &context.snapshot.revision,
    };
    persist_candidate_stage(
        &stage_context,
        candidate.candidate,
        candidate.candidate_revision,
        candidate.protected_changes,
    )
    .map(Some)
}

fn source_edit_report_json(report: SourceEditReport) -> serde_json::Value {
    let note_error = report.notes.as_ref().err();
    let note_warnings = report.notes.as_ref().ok();
    serde_json::json!({
        "schema": 1, "valid": true, "candidate_valid": true,
        "base_revision": report.base_revision, "candidate_revision": report.candidate_revision,
        "stage_id": report.stage_id, "edit_count": report.edit_count,
        "changes": {
            "implementation": {"modules": report.changed_modules},
            "contracts": report.protected_changes.contains(&"contracts".to_owned()),
            "effects": report.protected_changes.contains(&"effects".to_owned()),
            "domains": report.protected_changes.contains(&"domains".to_owned()),
            "notes": {"changed": report.notes_changed, "warnings": note_warnings, "error": note_error}
        },
        "protected_changes": report.protected_changes
    })
}

fn print_source_edit_report(request: &SourceEditRequest, report: serde_json::Value) -> ExitCode {
    if request.json {
        println!("{}", report);
    } else {
        println!("validated source edits; candidate was not written to project files");
        if let Some(stage_id) = report["stage_id"].as_str() {
            println!("staged as {stage_id}");
        }
    }
    ExitCode::SUCCESS
}

fn run_patch_request(request: PatchRequest) -> ExitCode {
    let context = match load_patch_context(&request.path, &request.old) {
        Ok(context) => context,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::FAILURE;
        }
    };
    let evaluation = evaluate_patch_request(&request, &context);
    let report = build_patch_report(&request, &context, evaluation);
    print_patch_report(&request, &context, report)
}

fn evaluate_patch_request(request: &PatchRequest, context: &PatchContext) -> CandidateEvaluation {
    let error = patch_request_error(request, context);
    evaluate_candidate(
        CandidateContext {
            request: CandidateRequest {
                path: &request.path,
                old: &request.old,
                new: &request.new,
                stage_requested: request.stage_requested,
            },
            project: &context.project,
            base_snapshot: &context.snapshot,
            base_revision: &context.snapshot.revision,
            affected: &context.affected,
        },
        error,
    )
}
