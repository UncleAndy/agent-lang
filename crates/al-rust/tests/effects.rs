use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::process::Command;

use al_core::FunctionAddress;
use al_rust::{BuildProfile, NativeProvider, compile_project_with_native_providers};

const ALERTS_HOST_RUNTIME_TEST: &str = r###"
#[cfg(test)]
mod host_runtime_acceptance {
    use std::collections::VecDeque;
    use std::ffi::c_void;

    use crate::__agentlang_host_abi_v1::{
        AgentLangHostApiV2, agentlang_entrypoint_v1, agentlang_entrypoint_v2,
    };

    #[derive(Default)]
    struct HostState {
        calls: Vec<(String, String)>,
        replies: VecDeque<(i32, Vec<u8>)>,
        releases: usize,
    }

    unsafe extern "C" fn invoke(
        user_data: *mut c_void,
        operation_ptr: *const u8,
        operation_len: usize,
        request_ptr: *const u8,
        request_len: usize,
        response_ptr: *mut *const u8,
        response_len: *mut usize,
    ) -> i32 {
        let state = unsafe { &mut *(user_data as *mut HostState) };
        let operation = unsafe { std::slice::from_raw_parts(operation_ptr, operation_len) };
        let request = unsafe { std::slice::from_raw_parts(request_ptr, request_len) };
        state.calls.push((
            std::str::from_utf8(operation).unwrap().to_owned(),
            std::str::from_utf8(request).unwrap().to_owned(),
        ));
        let Some((status, payload)) = state.replies.pop_front() else {
            return 1;
        };
        if status != 0 {
            return status;
        }
        let payload = payload.into_boxed_slice();
        let payload_len = payload.len();
        let payload_ptr = Box::into_raw(payload) as *const u8;
        unsafe {
            *response_ptr = payload_ptr;
            *response_len = payload_len;
        }
        0
    }

    unsafe extern "C" fn release(
        user_data: *mut c_void,
        response_ptr: *const u8,
        response_len: usize,
    ) {
        let state = unsafe { &mut *(user_data as *mut HostState) };
        if !response_ptr.is_null() {
            let response_slice = std::ptr::slice_from_raw_parts_mut(response_ptr as *mut u8, response_len);
            drop(unsafe { Box::from_raw(response_slice) });
        }
        state.releases += 1;
    }

    fn reply(json: &str) -> (i32, Vec<u8>) {
        (0, json.as_bytes().to_vec())
    }

    fn call(state: &mut HostState) -> (i32, Vec<u8>) {
        let api = AgentLangHostApiV2 {
            abi_version: 2,
            struct_size: std::mem::size_of::<AgentLangHostApiV2>(),
            user_data: state as *mut HostState as *mut c_void,
            invoke: Some(invoke),
            release: Some(release),
        };
        let input = br#"{"args":[]}"#;
        let mut output = [0xA5_u8; 512];
        let mut output_len = usize::MAX;
        let status = unsafe {
            agentlang_entrypoint_v2(
                &api,
                input.as_ptr(),
                input.len(),
                output.as_mut_ptr(),
                output.len(),
                &mut output_len,
            )
        };
        (status, output[..output_len.min(output.len())].to_vec())
    }

    #[test]
    fn alerts_orders_read_before_one_exact_summary_write() {
        let mut state = HostState {
            replies: VecDeque::from([
                reply(r#"{"Ok":["9","10","11","11"]}"#),
                reply(r#"{"Ok":null}"#),
            ]),
            ..HostState::default()
        };
        let (status, output) = call(&mut state);
        assert_eq!(status, 0);
        assert_eq!(output, br#"{"Ok":null}"#);
        assert_eq!(state.calls, [
            ("alerts::load".into(), r#"{"args":[]}"#.into()),
            ("alerts::save".into(), r#"{"args":["2"]}"#.into()),
        ]);
        assert_eq!(state.releases, 2);
    }

    #[test]
    fn unavailable_snapshot_returns_without_a_write() {
        let mut state = HostState {
            replies: VecDeque::from([reply(r#"{"Err":{"tag":"Unavailable"}}"#)]),
            ..HostState::default()
        };
        let (status, output) = call(&mut state);
        assert_eq!(status, 0);
        assert_eq!(output, br#"{"Err":{"tag":"Unavailable"}}"#);
        assert_eq!(state.calls.len(), 1);
        assert_eq!(state.calls[0].0, "alerts::load");
        assert_eq!(state.releases, 1);
    }

    #[test]
    fn empty_snapshot_writes_zero_once() {
        let mut state = HostState {
            replies: VecDeque::from([
                reply(r#"{"Ok":[]}"#),
                reply(r#"{"Ok":null}"#),
            ]),
            ..HostState::default()
        };
        let (status, output) = call(&mut state);
        assert_eq!(status, 0);
        assert_eq!(output, br#"{"Ok":null}"#);
        assert_eq!(state.calls[1], ("alerts::save".into(), r#"{"args":["0"]}"#.into()));
        assert_eq!(state.calls.len(), 2);
    }

    #[test]
    fn rejected_and_unknown_writes_are_returned_without_retry() {
        for fault in ["Rejected", "UnknownOutcome"] {
            let mut state = HostState {
                replies: VecDeque::from([
                    reply(r#"{"Ok":["11"]}"#),
                    reply(&format!(r#"{{"Err":{{"tag":"{fault}"}}}}"#)),
                ]),
                ..HostState::default()
            };
            let (status, output) = call(&mut state);
            assert_eq!(status, 0);
            assert_eq!(output, format!(r#"{{"Err":{{"tag":"{fault}"}}}}"#).as_bytes());
            assert_eq!(state.calls.len(), 2);
            assert_eq!(state.calls[1].0, "alerts::save");
            assert_eq!(state.releases, 2);
        }
    }

    #[test]
    fn rejected_host_transport_is_unavailable_without_retry() {
        let mut state = HostState {
            replies: VecDeque::from([(1, Vec::new())]),
            ..HostState::default()
        };
        let (status, output) = call(&mut state);
        assert_eq!(status, 4);
        assert!(output.is_empty());
        assert_eq!(state.calls.len(), 1);
        assert_eq!(state.releases, 0);
    }

    #[test]
    fn host_transport_uncertainty_is_not_retried_or_confused_with_domain_result() {
        let mut state = HostState {
            replies: VecDeque::from([(2, Vec::new())]),
            ..HostState::default()
        };
        let (status, output) = call(&mut state);
        assert_eq!(status, 5);
        assert!(output.is_empty());
        assert_eq!(state.calls.len(), 1);
        assert_eq!(state.releases, 0);
    }

    #[test]
    fn invalid_host_transport_status_is_treated_as_uncertain() {
        let mut state = HostState {
            replies: VecDeque::from([(7, Vec::new())]),
            ..HostState::default()
        };
        let (status, output) = call(&mut state);
        assert_eq!(status, 5);
        assert!(output.is_empty());
        assert_eq!(state.calls.len(), 1);
        assert_eq!(state.releases, 0);
    }

    #[test]
    fn malformed_host_response_has_a_distinct_abi_status() {
        let mut state = HostState {
            replies: VecDeque::from([reply("not-json")]),
            ..HostState::default()
        };
        let (status, output) = call(&mut state);
        assert_eq!(status, 6);
        assert!(output.is_empty());
        assert_eq!(state.releases, 1);
    }

    #[test]
    fn abi_v1_rejects_a_build_that_requires_host_context() {
        let input = br#"{"args":[]}"#;
        let mut output = [0_u8; 32];
        let mut output_len = usize::MAX;
        let status = unsafe {
            agentlang_entrypoint_v1(
                input.as_ptr(), input.len(), output.as_mut_ptr(), output.len(), &mut output_len,
            )
        };
        assert_eq!(status, 4);
        assert_eq!(output_len, 0);
    }
}
"###;

fn address(module_path: &str, function: &str) -> FunctionAddress {
    FunctionAddress {
        module_path: module_path.to_owned(),
        function: function.to_owned(),
    }
}

fn write_published_alerts(root: &Path) -> std::path::PathBuf {
    let source = root.join("alerts.al");
    fs::write(
        &source,
        include_str!("../../../docs/v0.1/examples/alerts.al"),
    )
    .expect("write published alerts source");
    source
}

fn append_host_runtime_test(project_dir: &Path) {
    let lib_path = project_dir.join("src/lib.rs");
    let mut lib = OpenOptions::new()
        .append(true)
        .open(lib_path)
        .expect("open generated library for host runtime acceptance checks");
    lib.write_all(ALERTS_HOST_RUNTIME_TEST.as_bytes())
        .expect("append host runtime acceptance checks");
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
        .expect("execute generated effect-provider project");
    assert!(
        output.status.success(),
        "generated effect-provider project failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn generated_project_lists_qualified_effects_from_the_entry_closure() {
    let temporary = tempfile::tempdir().expect("create temporary effect project");
    let source = write_published_alerts(temporary.path());
    let bindings = BTreeMap::from([
        (
            address("alerts", "load"),
            NativeProvider::JsonHostCallbackV2,
        ),
        (
            address("alerts", "save"),
            NativeProvider::JsonHostCallbackV2,
        ),
    ]);
    let generated = compile_project_with_native_providers(
        &source,
        "alerts::run",
        BuildProfile::Debug,
        &bindings,
    )
    .expect("compile published alerts graph");

    assert_eq!(
        generated.required_effects,
        std::collections::BTreeSet::from([
            "read(alerts::samples)".to_string(),
            "write(alerts::summary)".to_string(),
        ])
    );
}

#[test]
fn alerts_host_callbacks_preserve_results_order_and_once_semantics_in_debug_and_release() {
    let temporary = tempfile::tempdir().expect("create temporary alerts provider project");
    let source = write_published_alerts(temporary.path());
    let bindings = BTreeMap::from([
        (
            address("alerts", "load"),
            NativeProvider::JsonHostCallbackV2,
        ),
        (
            address("alerts", "save"),
            NativeProvider::JsonHostCallbackV2,
        ),
    ]);
    for profile in [BuildProfile::Debug, BuildProfile::Release] {
        let project_dir = temporary.path().join(profile.as_str());
        fs::create_dir_all(&project_dir).expect("create generated alerts project directory");
        let generated =
            compile_project_with_native_providers(&source, "alerts::run", profile, &bindings)
                .expect("compile alerts with explicit host callback providers");
        generated
            .write_to(&project_dir)
            .expect("write generated alerts Cargo project");
        append_host_runtime_test(&project_dir);
        run_generated_tests(&project_dir, profile);
    }
}
