use std::process::Command;

fn main() {
    println!("cargo:rerun-if-env-changed=CARGO");
    println!("cargo:rerun-if-env-changed=RUSTC");
    let cargo = resolve_tool(&std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string()));
    let rustc = resolve_tool(&std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_string()));
    emit_tool("AGENTLANG_BUILT_CARGO", "CARGO", &cargo);
    emit_tool("AGENTLANG_BUILT_RUSTC", "RUSTC", &rustc);
}

fn emit_tool(variable: &str, program: &str, path: &str) {
    println!("cargo:rustc-env={variable}_PATH={path}");
    println!("cargo:rustc-env={variable}_VERSION={}", tool_version(path));
    println!("cargo:rerun-if-env-changed={program}");
}

fn resolve_tool(program: &str) -> String {
    let path = std::path::Path::new(program);
    if path.is_absolute() || path.components().count() > 1 {
        return program.to_string();
    }
    for directory in std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()) {
        let candidate = directory.join(program);
        if candidate.is_file() {
            return candidate.to_string_lossy().into_owned();
        }
    }
    program.to_string()
}

fn tool_version(program: &str) -> String {
    let output = Command::new(program)
        .args(["--version", "--verbose"])
        .output()
        .unwrap_or_else(|error| panic!("cannot inspect {program}: {error}"));
    if !output.status.success() {
        panic!(
            "cannot inspect {program}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .collect::<Vec<_>>()
        .join(";")
}
