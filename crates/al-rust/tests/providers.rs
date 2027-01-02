use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::process::Command;

use al_core::FunctionAddress;
use al_rust::{
    BackendError, BuildProfile, GeneratedProject, NativeProvider,
    compile_project_with_graph_providers, compile_project_with_native_providers,
};

const PEAK_BOUNDARY_TEST: &str = r###"
#[cfg(test)]
mod provider_acceptance {
    use super::maximum;

    #[test]
    fn maximum_contract_edges() {
        assert_eq!(maximum(vec![]), 0);
        assert_eq!(maximum(vec![0, 0]), 0);
        assert_eq!(maximum(vec![7, 7]), 7);
        assert_eq!(maximum(vec![9, 3, 9]), 9);
        assert_eq!(maximum(vec![0, u64::MAX]), u64::MAX);
    }

    #[test]
    fn versioned_host_abi_round_trips_u64_as_canonical_decimal_json() {
        let input = br#"{"args":[["0","18446744073709551615"]]}"#;
        let mut output = [0_u8; 32];
        let mut output_len = 0;
        let status = unsafe {
            crate::__agentlang_host_abi_v1::agentlang_entrypoint_v1(
                input.as_ptr(), input.len(), output.as_mut_ptr(), output.len(), &mut output_len,
            )
        };
        assert_eq!(status, 0);
        assert_eq!(output_len, 22);
        assert_eq!(&output[..output_len], br#""18446744073709551615""#);
    }

    #[test]
    fn versioned_host_abi_reports_required_capacity_without_partial_output() {
        let input = br#"{"args":[["18446744073709551615"]]}"#;
        let mut output = [0xA5_u8; 4];
        let mut output_len = 0;
        let status = unsafe {
            crate::__agentlang_host_abi_v1::agentlang_entrypoint_v1(
                input.as_ptr(), input.len(), output.as_mut_ptr(), 4, &mut output_len,
            )
        };
        assert_eq!(status, 2);
        assert_eq!(output_len, 22);
        assert_eq!(output, [0xA5; 4]);
    }

    #[test]
    fn versioned_host_abi_rejects_malformed_and_noncanonical_inputs() {
        let mut output = [0_u8; 32];
        let mut output_len = 0;
        for input in [br#"not-json"#.as_slice(), br#"{"args":[["01"]]}"#.as_slice(), br#"{"args":[]}"#.as_slice()] {
            let status = unsafe {
                crate::__agentlang_host_abi_v1::agentlang_entrypoint_v1(
                    input.as_ptr(), input.len(), output.as_mut_ptr(), output.len(), &mut output_len,
                )
            };
            assert_eq!(status, 1);
            assert_eq!(output_len, 0);
        }
    }
}
"###;

const RANKING_MAXIMUM_TEST: &str = r###"
#[cfg(test)]
mod domain_independent_provider {
    use super::highest;

    #[test]
    fn highest_score_uses_the_approved_unsigned_maximum() {
        assert_eq!(highest(vec![]), 0);
        assert_eq!(highest(vec![0, 0]), 0);
        assert_eq!(highest(vec![7, 7]), 7);
        assert_eq!(highest(vec![2, 9, 9]), 9);
        assert_eq!(highest(vec![4, u64::MAX]), u64::MAX);
    }
}
"###;

fn write_ranking_source(root: &Path) -> std::path::PathBuf {
    let source = root.join("ranking.al");
    fs::write(
        &source,
        r#"agentlang 0.1;
module ranking;

external larger(a: U64, b: U64) -> U64 !pure stable idempotent {
    ensures core::ge(result, a);
    ensures core::ge(result, b);
    ensures core::or(core::eq(result, a), core::eq(result, b));
}

fn highest(scores: List<U64>) -> U64 !pure {
    @score: U64 = core::fold(scores, 0u64, &larger);
    return @score;
}"#,
    )
    .expect("write unrelated ranking source");
    source
}

fn native_ranking_bindings() -> BTreeMap<FunctionAddress, NativeProvider> {
    BTreeMap::from([(
        address("ranking", "larger"),
        NativeProvider::UnsignedMaximumV1,
    )])
}

fn append_ranking_test(project_dir: &Path) {
    let lib_path = project_dir.join("src/lib.rs");
    let mut lib = OpenOptions::new()
        .append(true)
        .open(lib_path)
        .expect("open generated ranking project for acceptance test");
    lib.write_all(RANKING_MAXIMUM_TEST.as_bytes())
        .expect("append domain-independence acceptance test");
}

fn run_ranking_profile(root: &Path, source: &Path, profile: BuildProfile) {
    let generated = compile_project_with_native_providers(
        source,
        "ranking::highest",
        profile,
        &native_ranking_bindings(),
    )
    .expect("bind the approved provider to an unrelated ranking module");
    assert!(generated.lib_rs.contains("::std::cmp::max"));
    let project_dir = root.join(profile.as_str());
    fs::create_dir_all(&project_dir).expect("create generated ranking project directory");
    generated
        .write_to(&project_dir)
        .expect("write generated ranking project");
    append_ranking_test(&project_dir);
    run_generated_tests(&project_dir, profile);
}

fn address(module_path: &str, function: &str) -> FunctionAddress {
    FunctionAddress {
        module_path: module_path.to_owned(),
        function: function.to_owned(),
    }
}

fn write_published_peak(root: &Path) -> std::path::PathBuf {
    let source = root.join("peak.al");
    fs::write(&source, include_str!("../../../docs/v0.1/examples/peak.al"))
        .expect("write published peak source");
    source
}

fn native_peak_bindings() -> BTreeMap<FunctionAddress, NativeProvider> {
    BTreeMap::from([(address("peak", "larger"), NativeProvider::UnsignedMaximumV1)])
}

fn compile_native_peak(source: &Path, profile: BuildProfile) -> GeneratedProject {
    compile_native_peak_at(source, "peak::maximum", profile)
        .expect("compile published peak with native maximum")
}

fn compile_native_peak_at(
    source: &Path,
    entry: &str,
    profile: BuildProfile,
) -> Result<GeneratedProject, BackendError> {
    compile_project_with_native_providers(source, entry, profile, &native_peak_bindings())
}

fn assert_provider_error(error: BackendError, expected: &str) {
    assert_eq!(error.stage(), "provider-resolution");
    assert!(
        error.to_string().contains(expected),
        "unexpected diagnostic: {error}"
    );
}

fn write_peak_note(root: &Path) {
    fs::write(
        root.join("peak.hum"),
        r#"version = 1
module = "peak"

[[note]]
target = "module"
locale = "en"
author = "human"
title = "Peak policy"
why = "This note changes no executable behavior."
revision = "local-note-revision"
"#,
    )
    .expect("write explanation-only sidecar");
}

#[derive(Clone, Copy)]
enum ProviderChoice {
    Native,
    Graph,
}

impl ProviderChoice {
    fn name(self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::Graph => "graph",
        }
    }
}

fn compile_peak(
    source: &Path,
    profile: BuildProfile,
    provider: ProviderChoice,
) -> GeneratedProject {
    match provider {
        ProviderChoice::Native => compile_project_with_native_providers(
            source,
            "peak::maximum",
            profile,
            &BTreeMap::from([(address("peak", "larger"), NativeProvider::UnsignedMaximumV1)]),
        )
        .expect("resolve the approved native maximum provider"),
        ProviderChoice::Graph => compile_project_with_graph_providers(
            source,
            "peak::maximum",
            profile,
            &BTreeMap::from([(address("peak", "larger"), address("peak", "local_larger"))]),
        )
        .expect("resolve the AgentLang graph provider"),
    }
}

fn assert_provider_metadata(project_dir: &Path, provider: ProviderChoice) {
    let path = project_dir.join("agentlang-native-providers.json");
    let selection: serde_json::Value =
        serde_json::from_slice(&fs::read(path).expect("read native provider selection"))
            .expect("parse native provider selection");
    if matches!(provider, ProviderChoice::Native) {
        assert_eq!(
            selection["entries"][0]["provider_id"],
            "agentlang.rust.u64-maximum@1"
        );
        assert_eq!(
            selection["entries"][0]["contract_revision"],
            "agentlang.math.unsigned-maximum/1"
        );
    } else {
        assert_eq!(selection["entries"].as_array().unwrap().len(), 0);
    }
}

fn append_peak_boundary_test(project_dir: &Path) {
    let lib_path = project_dir.join("src/lib.rs");
    let mut lib = OpenOptions::new()
        .append(true)
        .open(lib_path)
        .expect("open generated library for runtime acceptance checks");
    lib.write_all(PEAK_BOUNDARY_TEST.as_bytes())
        .expect("append runtime acceptance checks");
}

fn run_generated_tests(project_dir: &Path, profile: BuildProfile) {
    let mut command = Command::new("cargo");
    command
        .arg("test")
        .arg("--offline")
        .arg("--manifest-path")
        .arg(project_dir.join("Cargo.toml"))
        .env("CARGO_TARGET_DIR", project_dir.join("cargo-target"));
    if profile == BuildProfile::Release {
        command.arg("--release");
    }
    let output = command
        .output()
        .expect("execute generated provider project");
    assert!(
        output.status.success(),
        "generated provider project failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn run_provider_case(
    root: &Path,
    source: &Path,
    profile: BuildProfile,
    provider: ProviderChoice,
) -> String {
    let project_dir = root.join(format!("{}-{}", provider.name(), profile.as_str()));
    fs::create_dir_all(&project_dir).expect("create generated project directory");
    let generated = compile_peak(source, profile, provider);
    if matches!(provider, ProviderChoice::Native) {
        assert!(generated.lib_rs.contains("::std::cmp::max"));
    }
    generated
        .write_to(&project_dir)
        .expect("write generated Cargo project");
    let header = fs::read_to_string(project_dir.join("agentlang-abi-v1.h"))
        .expect("read generated C ABI header");
    assert!(header.contains("agentlang_entrypoint_v1"));
    assert!(header.contains("AGENTLANG_ABI_V1_OUTPUT_TOO_SMALL 2"));
    assert!(generated.cargo_toml.contains("\"cdylib\""));
    assert_provider_metadata(&project_dir, provider);
    append_peak_boundary_test(&project_dir);
    run_generated_tests(&project_dir, profile);
    generated.semantic_build_key
}

fn provider_build_keys(
    root: &Path,
    source: &Path,
) -> BTreeMap<(&'static str, &'static str), String> {
    let profiles = [
        ("debug", BuildProfile::Debug),
        ("release", BuildProfile::Release),
    ];
    let providers = [ProviderChoice::Native, ProviderChoice::Graph];
    let mut keys = BTreeMap::new();
    for (profile_name, profile) in profiles {
        for provider in providers {
            keys.insert(
                (profile_name, provider.name()),
                run_provider_case(root, source, profile, provider),
            );
        }
    }
    keys
}

fn assert_provider_keys_differ(keys: &BTreeMap<(&str, &str), String>) {
    assert_ne!(keys[&("debug", "native")], keys[&("debug", "graph")]);
    assert_ne!(keys[&("debug", "native")], keys[&("release", "native")]);
}

#[test]
fn native_unsigned_maximum_matches_graph_provider_for_the_same_peak_source() {
    let temporary = tempfile::tempdir().expect("create temporary provider acceptance project");
    let root = temporary.path();
    let source = write_published_peak(root);
    let keys = provider_build_keys(root, &source);
    assert_provider_keys_differ(&keys);
}

#[test]
fn native_unsigned_maximum_rejects_a_different_logical_contract() {
    let temporary = tempfile::tempdir().expect("create temporary provider mismatch project");
    let source = temporary.path().join("peak.al");
    let incompatible = include_str!("../../../docs/v0.1/examples/peak.al").replace(
        "ensures core::or(core::eq(result, a), core::eq(result, b));",
        "ensures core::eq(result, a);",
    );
    fs::write(&source, incompatible).expect("write source with a different provider contract");
    let error = compile_native_peak_at(&source, "peak::maximum", BuildProfile::Debug)
        .expect_err("reject a native provider whose catalog contract does not match");
    assert_provider_error(error, "agentlang.math.unsigned-maximum/1");
}

#[test]
fn native_unsigned_maximum_rejects_an_additional_resource_grant() {
    let temporary = tempfile::tempdir().expect("create temporary provider grant project");
    let source = temporary.path().join("peak.al");
    let published = include_str!("../../../docs/v0.1/examples/peak.al");
    let external = "external larger(a: U64, b: U64) -> U64 !pure stable idempotent";
    let effectful_external =
        "external larger(a: U64, b: U64) -> U64 !{read(samples)} stable idempotent";
    assert_eq!(published.matches(external).count(), 1);
    let source_text = published.replace(external, effectful_external).replace(
        "fn maximum(xs: List<U64>) -> U64 !pure",
        "fn maximum(xs: List<U64>) -> U64 !{read(samples)}",
    );
    fs::write(&source, source_text).expect("write source requiring an additional resource grant");

    let error = compile_native_peak_at(&source, "peak::maximum", BuildProfile::Debug)
        .expect_err("reject the pure catalog provider for an effectful external");
    assert_provider_error(error, "agentlang.math.unsigned-maximum/1");
}

#[test]
fn native_provider_binding_outside_selected_entry_closure_is_rejected() {
    let temporary = tempfile::tempdir().expect("create temporary unreachable binding project");
    let source = write_published_peak(temporary.path());
    let error = compile_native_peak_at(&source, "peak::left", BuildProfile::Debug)
        .expect_err("reject a provider outside the selected entry closure");
    assert_provider_error(error, "outside the selected entry closure");
}

#[test]
fn hum_only_changes_leave_generated_rust_and_semantic_build_key_unchanged() {
    let temporary = tempfile::tempdir().expect("create temporary semantic-key project");
    let root = temporary.path();
    let source = write_published_peak(root);
    let first = compile_native_peak(&source, BuildProfile::Debug);
    write_peak_note(root);
    let second = compile_native_peak(&source, BuildProfile::Debug);

    assert_eq!(first.lib_rs, second.lib_rs);
    assert_eq!(first.project_revision, second.project_revision);
    assert_eq!(first.semantic_build_key, second.semantic_build_key);
    assert!(first.semantic_build_key.starts_with("sha256:"));
}

#[test]
fn native_unsigned_maximum_works_unchanged_for_an_unrelated_ranking_module() {
    let temporary = tempfile::tempdir().expect("create unrelated ranking project");
    let source = write_ranking_source(temporary.path());
    for profile in [BuildProfile::Debug, BuildProfile::Release] {
        run_ranking_profile(temporary.path(), &source, profile);
    }
}
