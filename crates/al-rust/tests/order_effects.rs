use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output};

use al_core::FunctionAddress;
use al_rust::{BuildProfile, NativeProvider, compile_project_with_native_providers};

const ORDER_HOST_RUNTIME_TEST: &str = r###"
#[cfg(test)]
mod order_host_runtime_acceptance {
    use std::collections::VecDeque;
    use std::ffi::c_void;

    use crate::__agentlang_host_abi_v1::{AgentLangHostApiV2, agentlang_entrypoint_v2};

    #[derive(Default)]
    struct HostState {
        calls: Vec<String>,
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
        state.calls.push(format!(
            "{}:{}",
            std::str::from_utf8(operation).unwrap(),
            std::str::from_utf8(request).unwrap()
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

    fn call(state: &mut HostState) -> (i32, Vec<u8>) {
        let api = AgentLangHostApiV2 {
            abi_version: 2,
            struct_size: std::mem::size_of::<AgentLangHostApiV2>(),
            user_data: state as *mut HostState as *mut c_void,
            invoke: Some(invoke),
            release: Some(release),
        };
        let input = br#"{"args":[]}"#;
        let mut output = [0xA5_u8; 128];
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
    fn snapshot_returns_old_text_after_one_ordered_mark() {
        let mut state = HostState {
            replies: VecDeque::from([
                (0, br#""before""#.to_vec()),
                (0, b"null".to_vec()),
            ]),
            ..HostState::default()
        };
        let (status, output) = call(&mut state);
        assert_eq!(status, 0);
        assert_eq!(output, br#""before""#);
        assert_eq!(state.calls, [
            "order::inspect:{\"args\":[]}",
            "order::mark:{\"args\":[]}"
        ]);
        assert_eq!(state.releases, 2);
    }

    #[test]
    fn uncertain_mark_is_not_retried_and_does_not_return_a_success_value() {
        let mut state = HostState {
            replies: VecDeque::from([(0, br#""before""#.to_vec()), (2, Vec::new())]),
            ..HostState::default()
        };
        let (status, output) = call(&mut state);
        assert_eq!(status, 5);
        assert!(output.is_empty());
        assert_eq!(state.calls.len(), 2);
        assert_eq!(state.calls[1], "order::mark:{\"args\":[]}");
        assert_eq!(state.releases, 1);
    }
}
"###;

fn address(module_path: &str, function: &str) -> FunctionAddress {
    FunctionAddress {
        module_path: module_path.to_owned(),
        function: function.to_owned(),
    }
}

fn append_host_runtime_test(project_dir: &Path) {
    let mut generated_library = OpenOptions::new()
        .append(true)
        .open(project_dir.join("src/lib.rs"))
        .expect("open generated order library");
    generated_library
        .write_all(ORDER_HOST_RUNTIME_TEST.as_bytes())
        .expect("append order host runtime checks");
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
    let output = command.output().expect("run generated order tests");
    assert!(
        output.status.success(),
        "generated order project failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn assert_command_succeeded(output: &Output, action: &str) {
    assert!(
        output.status.success(),
        "{action} failed with {}:\n{}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn rustc_host_target() -> String {
    let output = Command::new("rustc")
        .arg("-vV")
        .output()
        .expect("query rustc host target");
    assert_command_succeeded(&output, "rustc host-target query");
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .expect("rustc -vV reports its host target")
        .to_owned()
}

fn build_generated_library(project_dir: &Path, profile: BuildProfile) -> std::path::PathBuf {
    let target_dir = project_dir.join("cargo-target");
    let host_target = rustc_host_target();
    let mut command = Command::new("cargo");
    command
        .arg("build")
        .arg("--offline")
        .arg("--target")
        .arg(&host_target)
        .arg("--manifest-path")
        .arg(project_dir.join("Cargo.toml"))
        .arg("--target-dir")
        .arg(&target_dir);
    if profile == BuildProfile::Release {
        command.arg("--release");
    }
    let output = command.output().expect("build generated shared library");
    assert_command_succeeded(&output, "generated library build");
    target_dir
        .join(host_target)
        .join(profile.as_str())
        .join("libagentlang_generated.so")
}

fn compile_c_host_client(project_dir: &Path, library: &Path) -> std::path::PathBuf {
    let source = project_dir.join("host_abi_v2_client.c");
    fs::write(&source, include_str!("fixtures/host_abi_v2_client.c"))
        .expect("write C host acceptance client");
    let executable = project_dir.join("host_abi_v2_client");
    let output = Command::new("cc")
        .arg("-std=c11")
        .arg("-Wall")
        .arg("-Wextra")
        .arg("-Werror")
        .arg("-I")
        .arg(project_dir)
        .arg(&source)
        .arg(library)
        .arg(format!(
            "-Wl,-rpath,{}",
            library.parent().unwrap().display()
        ))
        .arg("-o")
        .arg(&executable)
        .output()
        .expect("compile C host acceptance client");
    assert_command_succeeded(&output, "C host client compilation");
    executable
}

fn run_c_host_client(executable: &Path) {
    let output = Command::new(executable)
        .output()
        .expect("run C host acceptance client");
    assert_command_succeeded(&output, "C host client execution");
}

#[test]
fn order_host_callbacks_preserve_barrier_and_uncertain_write_semantics() {
    let temporary = tempfile::tempdir().expect("create temporary order project");
    let source = temporary.path().join("order.al");
    fs::write(
        &source,
        include_str!("../../../docs/v0.1/examples/order.al"),
    )
    .expect("write published order source");
    let bindings = BTreeMap::from([
        (
            address("order", "inspect"),
            NativeProvider::JsonHostCallbackV2,
        ),
        (address("order", "mark"), NativeProvider::JsonHostCallbackV2),
    ]);
    for profile in [BuildProfile::Debug, BuildProfile::Release] {
        let project_dir = temporary.path().join(profile.as_str());
        fs::create_dir_all(&project_dir).expect("create generated order directory");
        compile_project_with_native_providers(&source, "order::snapshot", profile, &bindings)
            .expect("compile order with callback bindings")
            .write_to(&project_dir)
            .expect("write generated order project");
        append_host_runtime_test(&project_dir);
        run_generated_tests(&project_dir, profile);
        let library = build_generated_library(&project_dir, profile);
        let client = compile_c_host_client(&project_dir, &library);
        run_c_host_client(&client);
    }
}
