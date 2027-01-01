use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::process::Command;

use al_rust::{BuildProfile, compile_project};

fn compile_debug(
    path: &Path,
    entry: &str,
) -> Result<al_rust::GeneratedProject, al_rust::BackendError> {
    compile_project(path, entry, BuildProfile::Debug)
}

fn check_generated_project(directory: &Path) {
    let output = Command::new("cargo")
        .arg("check")
        .arg("--offline")
        .arg("--manifest-path")
        .arg(directory.join("Cargo.toml"))
        .env("CARGO_TARGET_DIR", directory.join("cargo-target"))
        .output()
        .expect("compile generated Cargo project");
    assert!(
        output.status.success(),
        "generated project failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn record_fields_retain_the_nat_type_when_entry_uses_only_the_record() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    let source = temporary.path().join("counters.al");
    fs::write(
        &source,
        r#"agentlang 0.1;
module counters;
record Counters { total: Nat }
fn identity(counts: Counters) -> Counters !pure {
    return counts;
}
"#,
    )
    .expect("write AgentLang source");
    let generated =
        compile_debug(&source, "counters::identity").expect("lower checked record graph");
    generated
        .write_to(temporary.path())
        .expect("write generated Cargo project");

    let lib_path = temporary.path().join("src/lib.rs");
    let mut lib = OpenOptions::new()
        .append(true)
        .open(&lib_path)
        .expect("open generated library for acceptance tests");
    writeln!(
        lib,
        r#"
#[cfg(test)]
mod generated_acceptance {{
    use super::{{identity, Counters, Nat}};

    #[test]
    fn record_nat_field_round_trips() {{
        let counts = Counters {{ total: Nat::from(5_usize) }};
        assert_eq!(identity(counts).total, Nat::from(5_usize));
    }}

    #[test]
    fn host_abi_round_trips_record_fields_with_unbounded_nat_strings() {{
        let input = b"{{\"args\":[{{\"total\":\"340282366920938463463374607431768211456\"}}]}}";
        let mut output = [0_u8; 128];
        let mut output_len = 0;
        let status = unsafe {{
            crate::__agentlang_host_abi_v1::agentlang_entrypoint_v1(
                input.as_ptr(), input.len(), output.as_mut_ptr(), output.len(), &mut output_len,
            )
        }};
        assert_eq!(status, 0);
        assert_eq!(
            &output[..output_len],
            b"{{\"total\":\"340282366920938463463374607431768211456\"}}"
        );
    }}
}}
"#
    )
    .expect("append generated acceptance tests");

    let output = Command::new("cargo")
        .arg("test")
        .arg("--offline")
        .arg("--manifest-path")
        .arg(temporary.path().join("Cargo.toml"))
        .env("CARGO_TARGET_DIR", temporary.path().join("cargo-target"))
        .output()
        .expect("run generated Cargo project");
    assert!(
        output.status.success(),
        "generated project failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn list_length_uses_a_nat_representation_without_machine_integer_wrap_in_debug_and_release() {
    for (profile, build_profile) in [
        ("debug", BuildProfile::Debug),
        ("release", BuildProfile::Release),
    ] {
        let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
        let source = temporary.path().join("lengths.al");
        fs::write(
            &source,
            r#"agentlang 0.1;
module lengths;
fn size(xs: List<U64>) -> Nat !pure {
    @length: Nat = core::len(xs);
    return @length;
}
"#,
        )
        .expect("write AgentLang source");
        let generated = compile_project(&source, "lengths::size", build_profile)
            .expect("lower checked length graph");
        generated
            .write_to(temporary.path())
            .expect("write generated Cargo project");

        let lib_path = temporary.path().join("src/lib.rs");
        let mut lib = OpenOptions::new()
            .append(true)
            .open(&lib_path)
            .expect("open generated library for acceptance tests");
        writeln!(
            lib,
            r#"
#[cfg(test)]
mod generated_acceptance {{
    use super::{{size, Nat}};

    #[test]
    fn sizes_cover_empty_and_populated_lists() {{
        assert_eq!(size(vec![]), Nat::from(0_usize));
        assert_eq!(size(vec![4, 9, 2]), Nat::from(3_usize));
        assert_ne!(Nat::from(usize::MAX), Nat::from(usize::MAX - 1));
        assert_eq!(
            Nat::from(usize::MAX).limbs.len(),
            (usize::BITS as usize).div_ceil(u32::BITS as usize)
        );
    }}
}}
"#
        )
        .expect("append generated acceptance tests");

        let mut command = Command::new("cargo");
        command
            .arg("test")
            .arg("--offline")
            .arg("--manifest-path")
            .arg(temporary.path().join("Cargo.toml"))
            .env("CARGO_TARGET_DIR", temporary.path().join("cargo-target"));
        if profile == "release" {
            command.arg("--release");
        }
        let output = command.output().expect("run generated Cargo project");
        assert!(
            output.status.success(),
            "generated length {profile} project failed:\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn filter_then_fold_keeps_only_matching_list_values_in_debug_and_release() {
    for (profile, build_profile) in [
        ("debug", BuildProfile::Debug),
        ("release", BuildProfile::Release),
    ] {
        let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
        let source = temporary.path().join("numbers.al");
        fs::write(
            &source,
            r#"agentlang 0.1;
module numbers;
fn add(acc: U64, item: U64) -> U64 !pure {
    @sum: U64 = core::add(acc, item);
    return @sum;
}
fn even(item: U64) -> Bool !pure {
    @remainder: U64 = core::rem(item, 2u64);
    @matches: Bool = core::eq(@remainder, 0u64);
    return @matches;
}
fn sum_even(xs: List<U64>) -> U64 !pure {
    @selected: List<U64> = core::filter(xs, &even);
    @total: U64 = core::fold(@selected, 0u64, &add);
    return @total;
}
"#,
        )
        .expect("write AgentLang source");
        let generated = compile_project(&source, "numbers::sum_even", build_profile)
            .expect("lower checked filter and fold graph");
        generated
            .write_to(temporary.path())
            .expect("write generated Cargo project");

        let lib_path = temporary.path().join("src/lib.rs");
        let mut lib = OpenOptions::new()
            .append(true)
            .open(&lib_path)
            .expect("open generated library for acceptance tests");
        writeln!(
            lib,
            r#"
#[cfg(test)]
mod generated_acceptance {{
    use super::sum_even;

    #[test]
    fn selected_values_are_folded_including_empty_and_duplicate_inputs() {{
        assert_eq!(sum_even(vec![]), 0);
        assert_eq!(sum_even(vec![1, 3, 5]), 0);
        assert_eq!(sum_even(vec![1, 2, 2, 3, 4]), 8);
    }}
}}
"#
        )
        .expect("append generated acceptance tests");

        let mut command = Command::new("cargo");
        command
            .arg("test")
            .arg("--offline")
            .arg("--manifest-path")
            .arg(temporary.path().join("Cargo.toml"))
            .env("CARGO_TARGET_DIR", temporary.path().join("cargo-target"));
        if profile == "release" {
            command.arg("--release");
        }
        let output = command.output().expect("run generated Cargo project");
        assert!(
            output.status.success(),
            "generated filter/fold {profile} project failed:\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn fold_over_u64_lists_generates_and_runs_for_empty_and_populated_inputs() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    let source = temporary.path().join("numbers.al");
    fs::write(
        &source,
        r#"agentlang 0.1;
module numbers;
fn add(acc: U64, item: U64) -> U64 !pure {
    @sum: U64 = core::add(acc, item);
    return @sum;
}
fn sum(xs: List<U64>) -> U64 !pure {
    @total: U64 = core::fold(xs, 0u64, &add);
    return @total;
}
"#,
    )
    .expect("write AgentLang source");
    let generated = compile_debug(&source, "numbers::sum").expect("lower checked fold graph");
    generated
        .write_to(temporary.path())
        .expect("write generated Cargo project");

    let lib_path = temporary.path().join("src/lib.rs");
    let mut lib = OpenOptions::new()
        .append(true)
        .open(&lib_path)
        .expect("open generated library for acceptance tests");
    writeln!(
        lib,
        r#"
#[cfg(test)]
mod generated_acceptance {{
    use super::sum;

    #[test]
    fn sum_handles_empty_and_populated_lists() {{
        assert_eq!(sum(vec![]), 0);
        assert_eq!(sum(vec![9]), 9);
        assert_eq!(sum(vec![1, 2, 3, 4]), 10);
        assert!(std::panic::catch_unwind(|| sum(vec![u64::MAX, 1])).is_err());
    }}
}}
"#
    )
    .expect("append generated acceptance tests");

    for profile in ["debug", "release"] {
        let mut command = Command::new("cargo");
        command
            .arg("test")
            .arg("--offline")
            .arg("--manifest-path")
            .arg(temporary.path().join("Cargo.toml"))
            .env("CARGO_TARGET_DIR", temporary.path().join(profile));
        if profile == "release" {
            command.arg("--release");
        }
        let output = command.output().expect("run generated Cargo project");
        assert!(
            output.status.success(),
            "generated {profile} project failed:\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn u64_core_arithmetic_contracts_hold_in_debug_and_release() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    let source = temporary.path().join("arithmetic.al");
    fs::write(
        &source,
        r#"agentlang 0.1;
module arithmetic;
fn add(left: U64, right: U64) -> U64 !pure {
    @sum: U64 = core::add(left, right);
    return @sum;
}
fn subtract(left: U64, right: U64) -> U64 !pure {
    @difference: U64 = core::sub(left, right);
    return @difference;
}
fn multiply(left: U64, right: U64) -> U64 !pure {
    @product: U64 = core::mul(left, right);
    return @product;
}
fn remainder(left: U64, right: U64) -> U64 !pure {
    @remainder: U64 = core::rem(left, right);
    return @remainder;
}
fn run(left: U64, right: U64) -> U64 !pure {
    @sum: U64 = add(left, right);
    @difference: U64 = subtract(left, right);
    @product: U64 = multiply(left, right);
    @remainder: U64 = remainder(left, right);
    return @sum;
}
"#,
    )
    .expect("write AgentLang arithmetic source");
    let generated =
        compile_debug(&source, "arithmetic::run").expect("lower checked arithmetic graph");
    generated
        .write_to(temporary.path())
        .expect("write generated Cargo project");

    let lib_path = temporary.path().join("src/lib.rs");
    let mut lib = OpenOptions::new()
        .append(true)
        .open(&lib_path)
        .expect("open generated library for acceptance tests");
    writeln!(
        lib,
        r#"
#[cfg(test)]
mod generated_acceptance {{
    use super::{{add, multiply, remainder, subtract}};

    #[test]
    fn u64_operations_are_exact_and_reject_contract_violations() {{
        assert_eq!(add(u64::MAX - 1, 1), u64::MAX);
        assert_eq!(subtract(u64::MAX, u64::MAX), 0);
        assert_eq!(multiply(u64::MAX, 1), u64::MAX);
        assert_eq!(remainder(u64::MAX, 2), 1);
        assert!(std::panic::catch_unwind(|| add(u64::MAX, 1)).is_err());
        assert!(std::panic::catch_unwind(|| subtract(0, 1)).is_err());
        assert!(std::panic::catch_unwind(|| multiply(u64::MAX, 2)).is_err());
        assert!(std::panic::catch_unwind(|| remainder(1, 0)).is_err());
    }}
}}
"#
    )
    .expect("append generated acceptance tests");

    for profile in ["debug", "release"] {
        let mut command = Command::new("cargo");
        command
            .arg("test")
            .arg("--offline")
            .arg("--manifest-path")
            .arg(temporary.path().join("Cargo.toml"))
            .env("CARGO_TARGET_DIR", temporary.path().join(profile));
        if profile == "release" {
            command.arg("--release");
        }
        let output = command.output().expect("run generated Cargo project");
        assert!(
            output.status.success(),
            "generated {profile} project failed:\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn peak_local_larger_lowers_choose_and_runs_in_generated_rust() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/v0.1/examples/peak.al");
    let generated = compile_debug(&source, "peak::local_larger").expect("lower checked peak graph");
    let temporary = tempfile::tempdir().expect("create temporary generated project");
    generated
        .write_to(temporary.path())
        .expect("write generated Cargo project");

    let lib_path = temporary.path().join("src/lib.rs");
    let mut lib = OpenOptions::new()
        .append(true)
        .open(&lib_path)
        .expect("open generated library for acceptance tests");
    writeln!(
        lib,
        r#"
#[cfg(test)]
mod generated_acceptance {{
    use super::local_larger;

    #[test]
    fn maximum_preserves_left_and_right_and_equal_values() {{
        assert_eq!(local_larger(8, 3), 8);
        assert_eq!(local_larger(3, 8), 8);
        assert_eq!(local_larger(5, 5), 5);
        assert_eq!(local_larger(u64::MAX, 2), u64::MAX);
    }}
}}
"#
    )
    .expect("append generated acceptance tests");

    let output = Command::new("cargo")
        .arg("test")
        .arg("--offline")
        .arg("--manifest-path")
        .arg(temporary.path().join("Cargo.toml"))
        .env("CARGO_TARGET_DIR", temporary.path().join("cargo-target"))
        .output()
        .expect("run generated Cargo project");
    assert!(
        output.status.success(),
        "generated project failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

const CHOOSE_SOURCE: &str = r#"agentlang 0.1;
module choose;
fn identity(value: U64) -> U64 !pure { return value; }
fn fail(value: U64) -> U64 !pure {
    @remainder: U64 = core::rem(value, 0u64);
    return @remainder;
}
fn run(condition: Bool, value: U64) -> U64 !pure {
    @selected: U64 = core::choose(condition, value, &identity, &fail);
    return @selected;
}
"#;

const CHOOSE_ACCEPTANCE: &str = r#"
#[cfg(test)]
mod generated_acceptance {
    use super::run;

    #[test]
    fn unselected_failing_callback_is_not_invoked() {
        assert_eq!(run(true, 17), 17);
        assert!(std::panic::catch_unwind(|| run(false, 17)).is_err());
    }
}
"#;

const CASE_RESULT_SELECTION_SOURCE: &str = r#"agentlang 0.1;
module result_selection;
fn accepted(candidate: U64) -> U64 !pure {
    @next: U64 = core::add(candidate, 1u64);
    return @next;
}
fn rejected(error_code: U64) -> U64 !pure {
    @next: U64 = core::add(error_code, 2u64);
    return @next;
}
fn fail(dividend: U64) -> U64 !pure {
    @remainder: U64 = core::rem(dividend, 0u64);
    return @remainder;
}
fn run(candidate: U64) -> U64 !pure {
    @success: Result<U64, U64> = core::ok(candidate);
    @failure: Result<U64, U64> = core::err(candidate);
    @accepted: U64 = core::case_result(@success, &accepted, &fail);
    @rejected: U64 = core::case_result(@failure, &fail, &rejected);
    @total: U64 = core::add(@accepted, @rejected);
    return @total;
}
"#;

const CASE_RESULT_SELECTION_ACCEPTANCE: &str = r#"
#[cfg(test)]
mod generated_acceptance {
    use super::run;

    #[test]
    fn case_result_never_invokes_the_unselected_callback() {
        assert_eq!(run(7), 17);
    }
}
"#;

const MAXIMUM_SOURCE: &str = r#"agentlang 0.1;
module maximum;
record Pair { left: U64, right: U64 }
fn left(pair: Pair) -> U64 !pure { return pair.left; }
fn right(pair: Pair) -> U64 !pure { return pair.right; }
fn larger(a: U64, b: U64) -> U64 !pure {
    @pair: Pair = Pair(a, b);
    @left_wins: Bool = core::ge(a, b);
    @winner: U64 = core::choose(@left_wins, @pair, &left, &right);
    return @winner;
}
fn maximum(xs: List<U64>) -> U64 !pure {
    @peak: U64 = core::fold(xs, 0u64, &larger);
    return @peak;
}
"#;

const MAXIMUM_ACCEPTANCE: &str = r#"
#[cfg(test)]
mod generated_acceptance {
    use super::maximum;

    #[test]
    fn maximum_fold_covers_empty_equal_and_u64_boundary_inputs() {
        assert_eq!(maximum(vec![]), 0);
        assert_eq!(maximum(vec![3, 8, 8, 2]), 8);
        assert_eq!(maximum(vec![u64::MAX, 1, u64::MAX]), u64::MAX);
    }
}
"#;

const SCHEDULE_SOURCE: &str = r#"agentlang 0.1;
module schedule;
fn run(seed: U64) -> U64 !pure {
    @final: U64 = core::add(@later, 3u64);
    @later: U64 = core::mul(seed, 2u64);
    return @final;
}
"#;

const SCHEDULE_ACCEPTANCE: &str = r#"
#[cfg(test)]
mod generated_acceptance {
    use super::run;

    #[test]
    fn a_forward_dependency_is_evaluated_before_its_consumer() {
        assert_eq!(run(5), 13);
    }
}
"#;

const SHARED_READ_SOURCE: &str = r#"agentlang 0.1;
module shared_read;
record Summary { even_count: Nat, odd_count: Nat, mapped_count: Nat, total: U64 }
fn identity(value: U64) -> U64 !pure { return value; }
fn add(acc: U64, item: U64) -> U64 !pure {
    @sum: U64 = core::add(acc, item);
    return @sum;
}
fn is_even(value: U64) -> Bool !pure {
    @remainder: U64 = core::rem(value, 2u64);
    @matches: Bool = core::eq(@remainder, 0u64);
    return @matches;
}
fn is_odd(value: U64) -> Bool !pure {
    @even: Bool = is_even(value);
    @odd: Bool = core::not(@even);
    return @odd;
}
fn count_partition(xs: List<U64>) -> Summary !pure {
    @mapped: List<U64> = core::map(xs, &identity);
    @evens: List<U64> = core::filter(@mapped, &is_even);
    @odds: List<U64> = core::filter(@mapped, &is_odd);
    @remapped: List<U64> = core::map(@mapped, &identity);
    @sum: U64 = core::fold(@mapped, 0u64, &add);
    @even_count: Nat = core::len(@evens);
    @odd_count: Nat = core::len(@odds);
    @remapped_count: Nat = core::len(@remapped);
    @summary: Summary = Summary(@even_count, @odd_count, @remapped_count, @sum);
    return @summary;
}
"#;

const SHARED_READ_ACCEPTANCE: &str = r#"
#[cfg(test)]
mod generated_acceptance {
    use super::{Nat, count_partition};

    #[test]
    fn list_value_is_available_to_multiple_consumers() {
        let empty = count_partition(vec![]);
        assert_eq!(empty.even_count, Nat::from(0_usize));
        assert_eq!(empty.odd_count, Nat::from(0_usize));
        assert_eq!(empty.mapped_count, Nat::from(0_usize));
        assert_eq!(empty.total, 0);

        let partition = count_partition(vec![1, 2, 3, 4, 5]);
        assert_eq!(partition.even_count, Nat::from(2_usize));
        assert_eq!(partition.odd_count, Nat::from(3_usize));
        assert_eq!(partition.mapped_count, Nat::from(5_usize));
        assert_eq!(partition.total, 15);
    }
}
"#;

const RETURN_BARRIER_SOURCE: &str = r#"agentlang 0.1;
module return_barrier;
fn run(value: U64) -> U64 !pure {
    @unreturned: U64 = core::rem(value, 0u64);
    return value;
}
"#;

const RETURN_BARRIER_ACCEPTANCE: &str = r#"
#[cfg(test)]
mod generated_acceptance {
    use super::run;

    #[test]
    fn function_returns_only_after_all_nodes_complete() {
        assert!(std::panic::catch_unwind(|| run(7)).is_err());
    }
}
"#;

const SHARED_CALL_SOURCE: &str = r#"agentlang 0.1;
module shared_call;
fn size(xs: List<U64>) -> Nat !pure {
    @length: Nat = core::len(xs);
    return @length;
}
fn twice_size(xs: List<U64>) -> Nat !pure {
    @first: Nat = size(xs);
    @second: Nat = size(xs);
    @total: Nat = core::add(@first, @second);
    return @total;
}
fn nested_twice_size(xs: List<U64>) -> Nat !pure {
    @total: Nat = core::add(size(xs), size(xs));
    return @total;
}
fn both(xs: List<U64>) -> Nat !pure {
    @separate: Nat = twice_size(xs);
    @nested: Nat = nested_twice_size(xs);
    @total: Nat = core::add(@separate, @nested);
    return @total;
}
"#;

const SHARED_CALL_ACCEPTANCE: &str = r#"
#[cfg(test)]
mod generated_acceptance {
    use super::{Nat, both};

    #[test]
    fn function_arguments_can_be_read_by_multiple_callers() {
        assert_eq!(both(vec![]), Nat::from(0_usize));
        assert_eq!(both(vec![2, 4, 6]), Nat::from(12_usize));
    }
}
"#;

const SHARED_FOLD_SEED_SOURCE: &str = r#"agentlang 0.1;
module shared_fold;
fn add_nat(left: Nat, right: Nat) -> Nat !pure {
    @sum: Nat = core::add(left, right);
    return @sum;
}
fn fold_and_reuse_seed(xs: List<Nat>, seed: Nat) -> Nat !pure {
    @sum: Nat = core::fold(xs, seed, &add_nat);
    @total: Nat = core::add(@sum, seed);
    return @total;
}
"#;

const SHARED_FOLD_SEED_ACCEPTANCE: &str = r#"
#[cfg(test)]
mod generated_acceptance {
    use super::{Nat, fold_and_reuse_seed};

    #[test]
    fn fold_seed_remains_available_to_later_consumers() {
        assert_eq!(
            fold_and_reuse_seed(vec![Nat::from(2_usize), Nat::from(4_usize)], Nat::from(10_usize)),
            Nat::from(26_usize)
        );
    }
}
"#;

const SHARED_RECORD_FIELD_SOURCE: &str = r#"agentlang 0.1;
module shared_record;
record Packet { amount: Nat }
fn identity(value: Nat) -> Nat !pure {
    return value;
}
fn double_amount(amount: Nat) -> Nat !pure {
    @packet: Packet = Packet(amount);
    @first: Nat = identity(@packet.amount);
    @second: Nat = identity(@packet.amount);
    @total: Nat = core::add(@first, @second);
    return @total;
}
"#;

const SHARED_RECORD_FIELD_ACCEPTANCE: &str = r#"
#[cfg(test)]
mod generated_acceptance {
    use super::{Nat, double_amount};

    #[test]
    fn record_field_can_be_read_more_than_once() {
        assert_eq!(double_amount(Nat::from(21_usize)), Nat::from(42_usize));
    }
}
"#;

fn write_generated_fixture(root: &Path, source_name: &str, source: &str, entry: &str) {
    let source_dir = root.join("src");
    fs::create_dir_all(&source_dir).expect("create generated fixture sources");
    fs::write(
        root.join("AgentLang.toml"),
        "[project]\nlanguage = \"0.1\"\nsources = [\"src\"]\n",
    )
    .expect("write generated fixture manifest");
    fs::write(source_dir.join(source_name), source).expect("write generated fixture source");
    compile_debug(root, entry)
        .expect("lower generated acceptance fixture")
        .write_to(root)
        .expect("write generated Cargo project");
}

fn append_generated_acceptance(root: &Path, source: &str) {
    OpenOptions::new()
        .append(true)
        .open(root.join("src/lib.rs"))
        .expect("open generated library for acceptance test")
        .write_all(source.as_bytes())
        .expect("append generated acceptance test");
}

fn run_generated_profiles(root: &Path, scenario: &str) {
    for profile in ["debug", "release"] {
        let mut command = Command::new("cargo");
        command
            .arg("test")
            .arg("--offline")
            .arg("--manifest-path")
            .arg(root.join("Cargo.toml"))
            .env("CARGO_TARGET_DIR", root.join(profile));
        if profile == "release" {
            command.arg("--release");
        }
        let output = command.output().expect("run generated Cargo project");
        assert!(
            output.status.success(),
            "generated {scenario} {profile} project failed:\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn choose_executes_only_the_selected_callback_in_debug_and_release() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    write_generated_fixture(temporary.path(), "choose.al", CHOOSE_SOURCE, "choose::run");
    append_generated_acceptance(temporary.path(), CHOOSE_ACCEPTANCE);
    run_generated_profiles(temporary.path(), "choose");
}

#[test]
fn case_result_executes_only_the_selected_callback_in_debug_and_release() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    write_generated_fixture(
        temporary.path(),
        "result_selection.al",
        CASE_RESULT_SELECTION_SOURCE,
        "result_selection::run",
    );
    append_generated_acceptance(temporary.path(), CASE_RESULT_SELECTION_ACCEPTANCE);
    run_generated_profiles(temporary.path(), "case_result callback selection");
}

#[test]
fn published_peak_maximum_runs_with_its_agentlang_provider_in_both_profiles() {
    for (profile_name, profile) in [
        ("debug", BuildProfile::Debug),
        ("release", BuildProfile::Release),
    ] {
        let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
        let source = temporary.path().join("peak.al");
        fs::write(&source, include_str!("../../../docs/v0.1/examples/peak.al"))
            .expect("write published peak example");
        let bindings = BTreeMap::from([(
            al_core::FunctionAddress {
                module_path: "peak".into(),
                function: "larger".into(),
            },
            al_core::FunctionAddress {
                module_path: "peak".into(),
                function: "local_larger".into(),
            },
        )]);
        let generated = al_rust::compile_project_with_graph_providers(
            &source,
            "peak::maximum",
            profile,
            &bindings,
        )
        .expect("compile peak with explicit AgentLang provider");
        assert_eq!(generated.profile, profile);
        let generated_root = temporary.path().join(profile_name);
        generated
            .write_to(&generated_root)
            .expect("write provider-bound generated Cargo project");
        append_generated_acceptance(
            &generated_root,
            r#"
#[cfg(test)]
mod provider_acceptance {
    use super::maximum;

    #[test]
    fn provider_obeys_maximum_boundaries() {
        assert_eq!(maximum(vec![]), 0);
        assert_eq!(maximum(vec![7, 7, 3]), 7);
        assert_eq!(maximum(vec![1, u64::MAX, 5]), u64::MAX);
    }
}
"#,
        );
        let mut command = Command::new("cargo");
        command
            .arg("test")
            .arg("--offline")
            .arg("--manifest-path")
            .arg(generated_root.join("Cargo.toml"))
            .env("CARGO_TARGET_DIR", temporary.path().join("target"));
        if profile == BuildProfile::Release {
            command.arg("--release");
        }
        let output = command
            .output()
            .expect("run provider-bound generated project");
        assert!(
            output.status.success(),
            "provider-bound {profile_name} project failed:\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

const CROSS_MODULE_PROVIDER_APP: &str = r#"agentlang 0.1;
module app;
external larger(a: U64, b: U64) -> U64 !pure stable idempotent {
    ensures core::ge(result, a);
    ensures core::ge(result, b);
    ensures core::or(core::eq(result, a), core::eq(result, b));
}
fn maximum(xs: List<U64>) -> U64 !pure {
    @peak: U64 = core::fold(xs, 0u64, &larger);
    return @peak;
}
"#;

const CROSS_MODULE_PROVIDER_POLICY: &str = r#"agentlang 0.1;
module policy;
record Pair { a: U64, b: U64 }
fn left(pair: Pair) -> U64 !pure {
    return pair.a;
}
fn right(pair: Pair) -> U64 !pure {
    return pair.b;
}
fn larger(a: U64, b: U64) -> U64 !pure
    ensures core::ge(result, a);
    ensures core::ge(result, b);
    ensures core::or(core::eq(result, a), core::eq(result, b));
{
    @pair: Pair = Pair(a, b);
    @take_left: Bool = core::ge(a, b);
    @maximum: U64 = core::choose(@take_left, @pair, &left, &right);
    return @maximum;
}
"#;

const CROSS_MODULE_PROVIDER_ACCEPTANCE: &str = r#"
#[cfg(test)]
mod cross_module_provider_acceptance {
    use super::maximum;

    #[test]
    fn provider_obeys_maximum_boundaries() {
        assert_eq!(maximum(vec![]), 0);
        assert_eq!(maximum(vec![7, 7, 3]), 7);
        assert_eq!(maximum(vec![1, u64::MAX, 5]), u64::MAX);
    }
}
"#;

fn write_cross_module_provider_fixture(root: &Path) {
    let source_dir = root.join("src");
    fs::create_dir_all(&source_dir).expect("create AgentLang source directory");
    fs::write(
        root.join("AgentLang.toml"),
        "[project]\nlanguage = \"0.1\"\nsources = [\"src\"]\n",
    )
    .expect("write project manifest");
    fs::write(source_dir.join("app.al"), CROSS_MODULE_PROVIDER_APP).expect("write app module");
    fs::write(source_dir.join("policy.al"), CROSS_MODULE_PROVIDER_POLICY)
        .expect("write provider module");
}

#[test]
fn graph_provider_binding_resolves_provider_from_another_module() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    let root = temporary.path();
    write_cross_module_provider_fixture(root);
    let bindings = BTreeMap::from([(
        al_core::FunctionAddress {
            module_path: "app".into(),
            function: "larger".into(),
        },
        al_core::FunctionAddress {
            module_path: "policy".into(),
            function: "larger".into(),
        },
    )]);
    let generated = al_rust::compile_project_with_graph_providers(
        root,
        "app::maximum",
        BuildProfile::Debug,
        &bindings,
    )
    .expect("compile app using provider from another module");
    assert!(generated.source_map.iter().any(|entry| {
        entry.module == "policy" && entry.function == "larger" && entry.node_id == "maximum"
    }));
    generated
        .write_to(root)
        .expect("write cross-module provider Cargo project");
    append_generated_acceptance(root, CROSS_MODULE_PROVIDER_ACCEPTANCE);
    run_generated_profiles(root, "cross-module graph provider");
}

#[test]
fn graph_provider_binding_rejects_signature_mismatch() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    let source = temporary.path().join("peak.al");
    fs::write(&source, include_str!("../../../docs/v0.1/examples/peak.al"))
        .expect("write published peak example");
    let bindings = BTreeMap::from([(
        al_core::FunctionAddress {
            module_path: "peak".into(),
            function: "larger".into(),
        },
        al_core::FunctionAddress {
            module_path: "peak".into(),
            function: "maximum".into(),
        },
    )]);
    let error = al_rust::compile_project_with_graph_providers(
        &source,
        "peak::maximum",
        BuildProfile::Debug,
        &bindings,
    )
    .expect_err("reject a provider with a different signature");
    assert!(
        error.to_string().contains("does not match external"),
        "unexpected provider error: {error}"
    );
}

#[test]
fn graph_provider_binding_rejects_contract_mismatch() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    let source = temporary.path().join("linked.al");
    fs::write(
        &source,
        r#"agentlang 0.1;
module linked;
external relay(value: U64) -> U64 !pure stable idempotent {
    ensures core::eq(result, value);
}
fn provider(value: U64) -> U64 !pure {
    return value;
}
fn run(value: U64) -> U64 !pure {
    return relay(value);
}
"#,
    )
    .expect("write project with provider contract mismatch");
    let bindings = BTreeMap::from([(
        al_core::FunctionAddress {
            module_path: "linked".into(),
            function: "relay".into(),
        },
        al_core::FunctionAddress {
            module_path: "linked".into(),
            function: "provider".into(),
        },
    )]);
    let error = al_rust::compile_project_with_graph_providers(
        &source,
        "linked::run",
        BuildProfile::Debug,
        &bindings,
    )
    .expect_err("reject a provider that omits the external contract");
    assert!(
        error.to_string().contains("does not match external"),
        "unexpected provider error: {error}"
    );
}

#[test]
fn graph_provider_linking_rejects_indirect_recursion() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    let source = temporary.path().join("linked.al");
    fs::write(
        &source,
        r#"agentlang 0.1;
module linked;
external relay(value: U64) -> U64 !pure stable idempotent {
    ensures core::eq(result, value);
}
fn provider(value: U64) -> U64 !pure
    ensures core::eq(result, value);
{
    return relay(value);
}
fn run(value: U64) -> U64 !pure {
    return relay(value);
}
"#,
    )
    .expect("write linked-provider source");
    let bindings = BTreeMap::from([(
        al_core::FunctionAddress {
            module_path: "linked".into(),
            function: "relay".into(),
        },
        al_core::FunctionAddress {
            module_path: "linked".into(),
            function: "provider".into(),
        },
    )]);
    let error = al_rust::compile_project_with_graph_providers(
        &source,
        "linked::run",
        BuildProfile::Debug,
        &bindings,
    )
    .expect_err("reject a provider whose linked call graph is recursive");
    assert!(
        error.to_string().contains("linked recursion"),
        "unexpected provider error: {error}"
    );
}

#[test]
fn maximum_agentlang_fold_covers_acceptance_edges_in_debug_and_release() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    write_generated_fixture(
        temporary.path(),
        "maximum.al",
        MAXIMUM_SOURCE,
        "maximum::maximum",
    );
    append_generated_acceptance(temporary.path(), MAXIMUM_ACCEPTANCE);
    run_generated_profiles(temporary.path(), "maximum fold");
}

#[test]
fn backend_schedules_nodes_by_dependencies_not_declaration_order() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    write_generated_fixture(
        temporary.path(),
        "schedule.al",
        SCHEDULE_SOURCE,
        "schedule::run",
    );
    append_generated_acceptance(temporary.path(), SCHEDULE_ACCEPTANCE);
    run_generated_profiles(temporary.path(), "scheduling");
}

#[test]
fn shared_list_reads_remain_available_to_multiple_consumers_in_debug_and_release() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    write_generated_fixture(
        temporary.path(),
        "shared_read.al",
        SHARED_READ_SOURCE,
        "shared_read::count_partition",
    );
    append_generated_acceptance(temporary.path(), SHARED_READ_ACCEPTANCE);
    run_generated_profiles(temporary.path(), "shared reads");
}

#[test]
fn function_return_waits_for_every_graph_node_in_debug_and_release() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    write_generated_fixture(
        temporary.path(),
        "return_barrier.al",
        RETURN_BARRIER_SOURCE,
        "return_barrier::run",
    );
    append_generated_acceptance(temporary.path(), RETURN_BARRIER_ACCEPTANCE);
    run_generated_profiles(temporary.path(), "return barrier");
}

#[test]
fn shared_function_inputs_remain_available_to_multiple_consumers_in_debug_and_release() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    write_generated_fixture(
        temporary.path(),
        "shared_call.al",
        SHARED_CALL_SOURCE,
        "shared_call::both",
    );
    append_generated_acceptance(temporary.path(), SHARED_CALL_ACCEPTANCE);
    run_generated_profiles(temporary.path(), "shared function inputs");
}

#[test]
fn fold_seed_remains_available_to_later_consumers_in_debug_and_release() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    write_generated_fixture(
        temporary.path(),
        "shared_fold.al",
        SHARED_FOLD_SEED_SOURCE,
        "shared_fold::fold_and_reuse_seed",
    );
    append_generated_acceptance(temporary.path(), SHARED_FOLD_SEED_ACCEPTANCE);
    run_generated_profiles(temporary.path(), "shared fold seed");
}

#[test]
fn record_fields_remain_available_to_multiple_consumers_in_debug_and_release() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    write_generated_fixture(
        temporary.path(),
        "shared_record.al",
        SHARED_RECORD_FIELD_SOURCE,
        "shared_record::double_amount",
    );
    append_generated_acceptance(temporary.path(), SHARED_RECORD_FIELD_ACCEPTANCE);
    run_generated_profiles(temporary.path(), "shared record field");
}

#[test]
fn euclid_gcd_generates_and_executes_as_a_separate_rust_project() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/v0.1/examples/euclid.al");
    let generated = compile_debug(&source, "euclid::gcd").expect("lower checked euclid graph");
    let temporary = tempfile::tempdir().expect("create temporary generated project");
    generated
        .write_to(temporary.path())
        .expect("write generated Cargo project");

    let lib_path = temporary.path().join("src/lib.rs");
    let mut lib = OpenOptions::new()
        .append(true)
        .open(&lib_path)
        .expect("open generated library for acceptance tests");
    writeln!(
        lib,
        r#"
#[cfg(test)]
mod generated_acceptance {{
    use super::gcd;

    fn reference_gcd(mut a: u64, mut b: u64) -> u64 {{
        while b != 0 {{
            (a, b) = (b, a % b);
        }}
        a
    }}

    #[test]
    fn gcd_matches_boundary_and_regular_cases() {{
        assert_eq!(gcd(0, 0), 0);
        assert_eq!(gcd(0, 7), 7);
        assert_eq!(gcd(7, 0), 7);
        assert_eq!(gcd(48, 18), 6);
        assert_eq!(gcd(u64::MAX, 1), 1);
        for a in 0..64 {{
            for b in 0..64 {{
                assert_eq!(gcd(a, b), reference_gcd(a, b), "gcd({{a}}, {{b}})");
            }}
        }}
    }}
}}
"#
    )
    .expect("append generated acceptance tests");

    for profile in ["debug", "release"] {
        let mut command = Command::new("cargo");
        command
            .arg("test")
            .arg("--offline")
            .arg("--manifest-path")
            .arg(temporary.path().join("Cargo.toml"))
            .env("CARGO_TARGET_DIR", temporary.path().join(profile));
        if profile == "release" {
            command.arg("--release");
        }
        let output = command.output().expect("run generated Cargo project");
        assert!(
            output.status.success(),
            "generated {profile} project failed:\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    assert!(lib_path.is_file());
    let generated_source = fs::read_to_string(&lib_path).expect("read generated Rust source");
    let source_map: serde_json::Value = serde_json::from_slice(
        &fs::read(temporary.path().join("agentlang-source-map.json"))
            .expect("read generated source map"),
    )
    .expect("parse generated source map");
    let final_node = source_map["entries"]
        .as_array()
        .expect("source map entries are an array")
        .iter()
        .find(|entry| {
            entry["module"] == "euclid" && entry["function"] == "gcd" && entry["node_id"] == "final"
        })
        .expect("source map contains the final graph node");
    let mapped_line = final_node["generated_line"]
        .as_u64()
        .expect("generated line is an integer") as usize;
    assert!(
        generated_source
            .lines()
            .nth(mapped_line - 1)
            .expect("mapped line exists")
            .contains("let r#final")
    );
    assert!(
        fs::read_to_string(temporary.path().join("Cargo.toml"))
            .expect("read generated manifest")
            .contains("agentlang-generated")
    );
}

#[test]
fn cross_module_calls_generate_and_execute_in_debug_and_release() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    let source_dir = temporary.path().join("src");
    fs::create_dir(&source_dir).expect("create AgentLang source directory");
    fs::write(
        temporary.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.1\"\nsources = [\"src\"]\n",
    )
    .expect("write project manifest");
    fs::write(
        source_dir.join("math.al"),
        "agentlang 0.1;\nmodule math;\nfn double(value: U64) -> U64 !pure {\n    @twice: U64 = core::mul(value, 2u64);\n    return @twice;\n}\n",
    )
    .expect("write dependency module");
    fs::write(
        source_dir.join("app.al"),
        "agentlang 0.1;\nmodule app;\nfn run(value: U64) -> U64 !pure {\n    @doubled: U64 = math::double(value);\n    return @doubled;\n}\n",
    )
    .expect("write entry module");

    let generated = compile_debug(temporary.path(), "app::run")
        .expect("lower a checked cross-module compute call");
    assert!(generated.source_map.iter().any(|entry| {
        entry.module == "math" && entry.function == "double" && entry.node_id == "twice"
    }));
    generated
        .write_to(temporary.path())
        .expect("write generated Cargo project");

    let lib_path = temporary.path().join("src/lib.rs");
    let mut lib = OpenOptions::new()
        .append(true)
        .open(&lib_path)
        .expect("open generated library for acceptance tests");
    writeln!(
        lib,
        r#"
#[cfg(test)]
mod generated_acceptance {{
    use super::run;

    #[test]
    fn entry_calls_the_reachable_function_from_another_module() {{
        assert_eq!(run(0), 0);
        assert_eq!(run(21), 42);
        assert_eq!(run(u64::MAX / 2), (u64::MAX / 2) * 2);
    }}
}}
"#
    )
    .expect("append generated acceptance tests");

    for profile in ["debug", "release"] {
        let mut command = Command::new("cargo");
        command
            .arg("test")
            .arg("--offline")
            .arg("--manifest-path")
            .arg(temporary.path().join("Cargo.toml"))
            .env("CARGO_TARGET_DIR", temporary.path().join(profile));
        if profile == "release" {
            command.arg("--release");
        }
        let output = command.output().expect("run generated Cargo project");
        assert!(
            output.status.success(),
            "generated {profile} project failed:\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn cross_module_callbacks_generate_and_execute_in_debug_and_release() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    let source_dir = temporary.path().join("src");
    fs::create_dir(&source_dir).expect("create AgentLang source directory");
    fs::write(
        temporary.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.1\"\nsources = [\"src\"]\n",
    )
    .expect("write project manifest");
    fs::write(
        source_dir.join("math.al"),
        "agentlang 0.1;\nmodule math;\nfn add(acc: U64, item: U64) -> U64 !pure {\n    @sum: U64 = core::add(acc, item);\n    return @sum;\n}\nfn even(item: U64) -> Bool !pure {\n    @remainder: U64 = core::rem(item, 2u64);\n    @matches: Bool = core::eq(@remainder, 0u64);\n    return @matches;\n}\n",
    )
    .expect("write callback module");
    fs::write(
        source_dir.join("app.al"),
        "agentlang 0.1;\nmodule app;\nfn sum_even(xs: List<U64>) -> U64 !pure {\n    @selected: List<U64> = core::filter(xs, &math::even);\n    @total: U64 = core::fold(@selected, 0u64, &math::add);\n    return @total;\n}\n",
    )
    .expect("write entry module");

    let generated = compile_debug(temporary.path(), "app::sum_even")
        .expect("lower qualified callbacks from another module");
    assert!(generated.source_map.iter().any(|entry| {
        entry.module == "math" && entry.function == "even" && entry.node_id == "matches"
    }));
    assert!(generated.source_map.iter().any(|entry| {
        entry.module == "math" && entry.function == "add" && entry.node_id == "sum"
    }));
    generated
        .write_to(temporary.path())
        .expect("write generated Cargo project");

    let lib_path = temporary.path().join("src/lib.rs");
    let mut lib = OpenOptions::new()
        .append(true)
        .open(&lib_path)
        .expect("open generated library for acceptance tests");
    writeln!(
        lib,
        r#"
#[cfg(test)]
mod generated_acceptance {{
    use super::sum_even;

    #[test]
    fn filter_and_fold_invoke_only_the_referenced_callbacks() {{
        assert_eq!(sum_even(vec![]), 0);
        assert_eq!(sum_even(vec![1, 3, 5]), 0);
        assert_eq!(sum_even(vec![1, 2, 2, 3, 4]), 8);
    }}
}}
"#
    )
    .expect("append generated acceptance tests");

    for profile in ["debug", "release"] {
        let mut command = Command::new("cargo");
        command
            .arg("test")
            .arg("--offline")
            .arg("--manifest-path")
            .arg(temporary.path().join("Cargo.toml"))
            .env("CARGO_TARGET_DIR", temporary.path().join(profile));
        if profile == "release" {
            command.arg("--release");
        }
        let output = command.output().expect("run generated Cargo project");
        assert!(
            output.status.success(),
            "generated {profile} project failed:\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn result_tags_and_case_result_lower_and_execute_in_debug_and_release() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    let source_dir = temporary.path().join("src");
    fs::create_dir(&source_dir).expect("create AgentLang source directory");
    fs::write(
        temporary.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.1\"\nsources = [\"src\"]\n",
    )
    .expect("write project manifest");
    fs::write(
        source_dir.join("app.al"),
        "agentlang 0.1;\nmodule app;\nfn accept(value: U64) -> U64 !pure {\n    @twice: U64 = core::mul(value, 2u64);\n    return @twice;\n}\nfn reject(error: U64) -> U64 !pure {\n    @offset: U64 = core::add(error, 100u64);\n    return @offset;\n}\nfn run(value: U64) -> U64 !pure {\n    @success: Result<U64, U64> = core::ok(value);\n    @failure: Result<U64, U64> = core::err(value);\n    @accepted: U64 = core::case_result(@success, &accept, &reject);\n    @rejected: U64 = core::case_result(@failure, &accept, &reject);\n    @total: U64 = core::add(@accepted, @rejected);\n    return @total;\n}\n",
    )
    .expect("write Result and callback graph");

    let generated = compile_debug(temporary.path(), "app::run")
        .expect("lower Result constructors and case analysis");
    assert!(generated.source_map.iter().any(|entry| {
        entry.module == "app" && entry.function == "run" && entry.node_id == "accepted"
    }));
    generated
        .write_to(temporary.path())
        .expect("write generated Cargo project");

    let lib_path = temporary.path().join("src/lib.rs");
    let mut lib = OpenOptions::new()
        .append(true)
        .open(&lib_path)
        .expect("open generated library for acceptance tests");
    writeln!(
        lib,
        r#"
#[cfg(test)]
mod generated_acceptance {{
    use super::run;

    #[test]
    fn result_tags_select_only_their_payload_callback() {{
        assert_eq!(run(7), 121);
    }}
}}
"#
    )
    .expect("append generated acceptance test");

    for profile in ["debug", "release"] {
        let mut command = Command::new("cargo");
        command
            .arg("test")
            .arg("--offline")
            .arg("--manifest-path")
            .arg(temporary.path().join("Cargo.toml"))
            .env("CARGO_TARGET_DIR", temporary.path().join(profile));
        if profile == "release" {
            command.arg("--release");
        }
        let output = command.output().expect("run generated Cargo project");
        assert!(
            output.status.success(),
            "generated {profile} project failed:\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn cross_module_result_values_lower_and_execute_in_debug_and_release() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    let source_dir = temporary.path().join("src");
    fs::create_dir(&source_dir).expect("create AgentLang source directory");
    fs::write(
        temporary.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.1\"\nsources = [\"src\"]\n",
    )
    .expect("write project manifest");
    fs::write(
        source_dir.join("math.al"),
        "agentlang 0.1;\nmodule math;\nfn wrap(value: U64) -> Result<U64, U64> !pure {\n    @wrapped: Result<U64, U64> = core::ok(value);\n    return @wrapped;\n}\n",
    )
    .expect("write Result-producing dependency module");
    fs::write(
        source_dir.join("app.al"),
        "agentlang 0.1;\nmodule app;\nfn accept(value: U64) -> U64 !pure {\n    @twice: U64 = core::mul(value, 2u64);\n    return @twice;\n}\nfn reject(error: U64) -> U64 !pure {\n    @offset: U64 = core::add(error, 100u64);\n    return @offset;\n}\nfn run(value: U64) -> U64 !pure {\n    @wrapped: Result<U64, U64> = math::wrap(value);\n    @answer: U64 = core::case_result(@wrapped, &accept, &reject);\n    return @answer;\n}\n",
    )
    .expect("write entry module");

    let generated =
        compile_debug(temporary.path(), "app::run").expect("lower a cross-module Result value");
    assert!(generated.source_map.iter().any(|entry| {
        entry.module == "math" && entry.function == "wrap" && entry.node_id == "wrapped"
    }));
    generated
        .write_to(temporary.path())
        .expect("write generated Cargo project");

    let lib_path = temporary.path().join("src/lib.rs");
    let mut lib = OpenOptions::new()
        .append(true)
        .open(&lib_path)
        .expect("open generated library for acceptance tests");
    writeln!(
        lib,
        r#"
#[cfg(test)]
mod generated_acceptance {{
    use super::run;

    #[test]
    fn entry_consumes_a_result_from_another_module() {{
        assert_eq!(run(21), 42);
    }}
}}
"#
    )
    .expect("append generated acceptance test");

    for profile in ["debug", "release"] {
        let mut command = Command::new("cargo");
        command
            .arg("test")
            .arg("--offline")
            .arg("--manifest-path")
            .arg(temporary.path().join("Cargo.toml"))
            .env("CARGO_TARGET_DIR", temporary.path().join(profile));
        if profile == "release" {
            command.arg("--release");
        }
        let output = command.output().expect("run generated Cargo project");
        assert!(
            output.status.success(),
            "generated {profile} project failed:\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn generated_helper_symbols_do_not_collide_with_entry_names() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    let source_dir = temporary.path().join("src");
    fs::create_dir(&source_dir).expect("create AgentLang source directory");
    fs::write(
        temporary.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.1\"\nsources = [\"src\"]\n",
    )
    .expect("write project manifest");
    fs::write(
        source_dir.join("math.al"),
        "agentlang 0.1;\nmodule math;\nfn double(value: U64) -> U64 !pure {\n    return value;\n}\n",
    )
    .expect("write dependency module");
    fs::write(
        source_dir.join("app.al"),
        "agentlang 0.1;\nmodule app;\nfn __agentlang_fn_1_double(value: U64) -> U64 !pure {\n    @result: U64 = math::double(value);\n    return @result;\n}\n",
    )
    .expect("write entry module");

    let generated = compile_debug(temporary.path(), "app::__agentlang_fn_1_double")
        .expect("lower an entry whose name matches the default helper symbol");
    generated
        .write_to(temporary.path())
        .expect("write generated Cargo project");
    let lib_path = temporary.path().join("src/lib.rs");
    let mut lib = OpenOptions::new()
        .append(true)
        .open(&lib_path)
        .expect("open generated library for acceptance tests");
    writeln!(
        lib,
        r#"
#[cfg(test)]
mod generated_acceptance {{
    use super::__agentlang_fn_1_double;

    #[test]
    fn entry_executes_after_internal_symbol_allocation() {{
        assert_eq!(__agentlang_fn_1_double(42), 42);
    }}
}}
"#
    )
    .expect("append generated acceptance test");

    let output = Command::new("cargo")
        .arg("test")
        .arg("--offline")
        .arg("--manifest-path")
        .arg(temporary.path().join("Cargo.toml"))
        .env("CARGO_TARGET_DIR", temporary.path().join("target"))
        .output()
        .expect("run generated Cargo project");
    assert!(
        output.status.success(),
        "generated project failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn preconditions_and_postconditions_execute_in_debug_and_release() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    let source_dir = temporary.path().join("src");
    fs::create_dir(&source_dir).expect("create AgentLang source directory");
    fs::write(
        temporary.path().join("AgentLang.toml"),
        r#"[project]
language = "0.1"
sources = ["src"]
"#,
    )
    .expect("write project manifest");
    fs::write(
        source_dir.join("contracts.al"),
        r#"agentlang 0.1;
module contracts;
fn positive(value: U64) -> U64 !pure
    requires core::gt(value, 0u64);
    ensures core::gt(result, 0u64);
{
    return value;
}
fn invalid_post(value: U64) -> U64 !pure
    ensures core::gt(result, value);
{
    return value;
}
"#,
    )
    .expect("write contract fixture");

    let positive_dir = temporary.path().join("generated-positive");
    let positive = compile_debug(temporary.path(), "contracts::positive")
        .expect("lower pre- and postcondition function");
    positive
        .write_to(&positive_dir)
        .expect("write generated contract project");
    let mut positive_lib = OpenOptions::new()
        .append(true)
        .open(positive_dir.join("src/lib.rs"))
        .expect("open generated precondition test library");
    writeln!(
        positive_lib,
        r#"
#[cfg(test)]
mod generated_contract_acceptance {{
    use super::positive;

    #[test]
    fn precondition_is_checked_and_valid_result_is_returned() {{
        assert_eq!(positive(9), 9);
        assert!(std::panic::catch_unwind(|| positive(0)).is_err());
    }}
}}
"#
    )
    .expect("append generated precondition acceptance test");

    let invalid_post_dir = temporary.path().join("generated-invalid-post");
    let invalid_post = compile_debug(temporary.path(), "contracts::invalid_post")
        .expect("lower postcondition function");
    invalid_post
        .write_to(&invalid_post_dir)
        .expect("write generated postcondition project");
    let mut invalid_post_lib = OpenOptions::new()
        .append(true)
        .open(invalid_post_dir.join("src/lib.rs"))
        .expect("open generated postcondition test library");
    writeln!(
        invalid_post_lib,
        r#"
#[cfg(test)]
mod generated_contract_acceptance {{
    use super::invalid_post;

    #[test]
    fn postcondition_is_checked_after_computation() {{
        assert!(std::panic::catch_unwind(|| invalid_post(9)).is_err());
    }}
}}
"#
    )
    .expect("append generated postcondition acceptance test");

    for (kind, directory) in [
        ("precondition", positive_dir),
        ("postcondition", invalid_post_dir),
    ] {
        for profile in ["debug", "release"] {
            let mut command = Command::new("cargo");
            command
                .arg("test")
                .arg("--offline")
                .arg("--manifest-path")
                .arg(directory.join("Cargo.toml"))
                .env(
                    "CARGO_TARGET_DIR",
                    temporary.path().join(format!("{kind}-{profile}")),
                );
            if profile == "release" {
                command.arg("--release");
            }
            let output = command.output().expect("run generated Cargo project");
            assert!(
                output.status.success(),
                "generated {kind} {profile} project failed:\n{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }
}

#[test]
fn cross_module_nominal_record_values_execute_in_debug_and_release() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    let source_dir = temporary.path().join("src");
    fs::create_dir(&source_dir).expect("create AgentLang source directory");
    fs::write(
        temporary.path().join("AgentLang.toml"),
        r#"[project]
language = "0.1"
sources = ["src"]
"#,
    )
    .expect("write project manifest");
    fs::write(
        source_dir.join("types.al"),
        r#"agentlang 0.1;
module types;
record Box { zeta: U64, alpha: U64 }
fn wrap(first: U64, second: U64) -> Box !pure {
    @boxed: Box = Box(first, second);
    return @boxed;
}
"#,
    )
    .expect("write record module");
    fs::write(
        source_dir.join("app.al"),
        r#"agentlang 0.1;
module app;
fn encode(first: U64, second: U64) -> U64 !pure {
    @boxed: types::Box = types::wrap(first, second);
    @tens: U64 = core::mul(@boxed.zeta, 10u64);
    @encoded: U64 = core::add(@tens, @boxed.alpha);
    return @encoded;
}
"#,
    )
    .expect("write entry module");

    let generated = compile_debug(temporary.path(), "app::encode")
        .expect("lower and project multi-field cross-module nominal record values");
    generated
        .write_to(temporary.path())
        .expect("write generated Cargo project");
    let lib_path = temporary.path().join("src/lib.rs");
    let mut lib = OpenOptions::new()
        .append(true)
        .open(&lib_path)
        .expect("open generated library for acceptance test");
    writeln!(
        lib,
        r#"
#[cfg(test)]
mod generated_acceptance {{
    use super::encode;

    #[test]
    fn record_value_and_field_cross_module_boundary() {{
        assert_eq!(encode(4, 2), 42);
    }}
}}
"#
    )
    .expect("append generated nominal record acceptance test");

    for profile in ["debug", "release"] {
        let mut command = Command::new("cargo");
        command
            .arg("test")
            .arg("--offline")
            .arg("--manifest-path")
            .arg(temporary.path().join("Cargo.toml"))
            .env("CARGO_TARGET_DIR", temporary.path().join(profile));
        if profile == "release" {
            command.arg("--release");
        }
        let output = command.output().expect("run generated Cargo project");
        assert!(
            output.status.success(),
            "generated cross-module record {profile} project failed:\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn cross_module_record_entry_arguments_execute_in_debug_and_release() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    let source_dir = temporary.path().join("src");
    fs::create_dir(&source_dir).expect("create AgentLang source directory");
    fs::write(
        temporary.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.1\"\nsources = [\"src\"]\n",
    )
    .expect("write project manifest");
    fs::write(
        source_dir.join("types.al"),
        "agentlang 0.1;\nmodule types;\nrecord Box { value: U64 }\n",
    )
    .expect("write record module");
    fs::write(
        source_dir.join("app.al"),
        "agentlang 0.1;\nmodule app;\nfn extract(value: types::Box) -> U64 !pure {\n    return value.value;\n}\n",
    )
    .expect("write entry module");

    let generated = compile_debug(temporary.path(), "app::extract")
        .expect("lower a cross-module nominal entry parameter");
    generated
        .write_to(temporary.path())
        .expect("write generated Cargo project");
    let lib_path = temporary.path().join("src/lib.rs");
    let mut lib = OpenOptions::new()
        .append(true)
        .open(&lib_path)
        .expect("open generated library for acceptance test");
    writeln!(
        lib,
        r#"
#[cfg(test)]
mod generated_acceptance {{
    use super::{{extract, __agentlang_records_7479706573}};

    #[test]
    fn selected_entry_accepts_a_record_from_another_module() {{
        assert_eq!(extract(__agentlang_records_7479706573::Box {{ value: 42 }}), 42);
    }}
}}
"#
    )
    .expect("append generated cross-module entry acceptance test");

    for profile in ["debug", "release"] {
        let mut command = Command::new("cargo");
        command
            .arg("test")
            .arg("--offline")
            .arg("--manifest-path")
            .arg(temporary.path().join("Cargo.toml"))
            .env("CARGO_TARGET_DIR", temporary.path().join(profile));
        if profile == "release" {
            command.arg("--release");
        }
        let output = command.output().expect("run generated Cargo project");
        assert!(
            output.status.success(),
            "generated cross-module entry {profile} project failed:\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn cross_module_record_entry_arguments_emit_nested_nat_runtime_in_debug_and_release() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    let source_dir = temporary.path().join("src");
    fs::create_dir(&source_dir).expect("create AgentLang source directory");
    fs::write(
        temporary.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.1\"\nsources = [\"src\"]\n",
    )
    .expect("write project manifest");
    fs::write(
        source_dir.join("types.al"),
        "agentlang 0.1;\nmodule types;\nrecord Box { value: Nat }\n",
    )
    .expect("write record module");
    fs::write(
        source_dir.join("app.al"),
        "agentlang 0.1;\nmodule app;\nfn same(value: types::Box) -> Bool !pure {\n    @same: Bool = core::eq(value.value, value.value);\n    return @same;\n}\n",
    )
    .expect("write entry module");

    let generated = compile_debug(temporary.path(), "app::same")
        .expect("lower a record argument whose field needs Nat runtime support");
    generated
        .write_to(temporary.path())
        .expect("write generated Cargo project");
    let lib_path = temporary.path().join("src/lib.rs");
    let mut lib = OpenOptions::new()
        .append(true)
        .open(&lib_path)
        .expect("open generated library for acceptance test");
    writeln!(
        lib,
        r#"
#[cfg(test)]
mod generated_acceptance {{
    use super::{{same, __agentlang_records_7479706573, Nat}};

    #[test]
    fn nested_nat_field_is_available_to_the_entry() {{
        assert!(same(__agentlang_records_7479706573::Box {{ value: Nat::from(1_usize) }}));
    }}
}}
"#
    )
    .expect("append generated nested-Nat acceptance test");

    for profile in ["debug", "release"] {
        let mut command = Command::new("cargo");
        command
            .arg("test")
            .arg("--offline")
            .arg("--manifest-path")
            .arg(temporary.path().join("Cargo.toml"))
            .env("CARGO_TARGET_DIR", temporary.path().join(profile));
        if profile == "release" {
            command.arg("--release");
        }
        let output = command.output().expect("run generated Cargo project");
        assert!(
            output.status.success(),
            "generated cross-module nested-Nat {profile} project failed:\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

const FOREIGN_RECORD_EXTERNAL_CONSUMER: &str = r#"use agentlang_generated::{
    extract, State, __agentlang_records_6c656166, __agentlang_records_7479706573,
};

fn main() {
    let counter = __agentlang_records_6c656166::Counter { amount: 42 };
    let boxed = __agentlang_records_7479706573::Box { counter };
    let summary = extract(boxed);
    assert_eq!(summary.amount, 42);
    assert!(matches!(summary.state, State::Ready));
}
"#;

const FOREIGN_RECORD_CONSUMER_LEAF: &str = r#"agentlang 0.1;
module leaf;
record Counter { amount: U64 }
"#;

const FOREIGN_RECORD_CONSUMER_TYPES: &str = r#"agentlang 0.1;
module types;
record Box { counter: leaf::Counter }
"#;

const FOREIGN_RECORD_CONSUMER_SERVICE: &str = r#"agentlang 0.1;
module service;
fn relay(value: types::Box) -> types::Box !pure {
    return value;
}
fn get_amount(value: types::Box) -> U64 !pure {
    return value.counter.amount;
}
"#;

const FOREIGN_RECORD_CONSUMER_APP: &str = r#"agentlang 0.1;
module app;
enum State { Ready, Failed }
record Summary { amount: U64, state: State }
fn extract(value: types::Box) -> Summary !pure {
    @relayed: types::Box = service::relay(value);
    @amount: U64 = service::get_amount(@relayed);
    @state: State = State::Ready();
    @summary: Summary = Summary(@amount, @state);
    return @summary;
}
"#;

const FOREIGN_RECORD_CONSUMER_ACCEPTANCE: &str = r#"
#[cfg(test)]
mod generated_acceptance {
    use super::{extract, State, __agentlang_records_6c656166, __agentlang_records_7479706573};

    #[test]
    fn dependency_and_entry_nominal_types_are_public() {
        let counter = __agentlang_records_6c656166::Counter { amount: 42 };
        let boxed = __agentlang_records_7479706573::Box { counter };
        let summary = extract(boxed);
        assert_eq!(summary.amount, 42);
        assert!(matches!(summary.state, State::Ready));
    }
}
"#;

fn write_external_consumer(root: &Path, source: &str) {
    let consumer = root.join("consumer");
    fs::create_dir_all(consumer.join("src")).expect("create external consumer crate");
    fs::write(
        consumer.join("Cargo.toml"),
        "[package]\nname = \"generated-consumer\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\nagentlang-generated = { path = \"..\" }\n",
    )
    .expect("write external consumer manifest");
    fs::write(consumer.join("src/main.rs"), source).expect("write external consumer entry");
}

fn run_external_consumer_profile(root: &Path, profile: &str, scenario: &str) {
    let consumer = root.join("consumer");
    let mut command = Command::new("cargo");
    command
        .arg("run")
        .arg("--offline")
        .arg("--manifest-path")
        .arg(consumer.join("Cargo.toml"))
        .env("CARGO_TARGET_DIR", root.join(format!("consumer-{profile}")));
    if profile == "release" {
        command.arg("--release");
    }
    let output = command.output().expect("run external generated consumer");
    assert!(
        output.status.success(),
        "external consumer {scenario} {profile} failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn run_external_consumer_profiles(root: &Path, scenario: &str) {
    for profile in ["debug", "release"] {
        run_external_consumer_profile(root, profile, scenario);
    }
}

fn write_foreign_record_fixture(root: &Path) {
    let source_dir = root.join("src");
    fs::create_dir_all(&source_dir).expect("create AgentLang source directory");
    fs::write(source_dir.join("leaf.al"), FOREIGN_RECORD_CONSUMER_LEAF)
        .expect("write transitive record module");
    fs::write(
        source_dir.join("service.al"),
        FOREIGN_RECORD_CONSUMER_SERVICE,
    )
    .expect("write dependency service module");
    fs::write(source_dir.join("app.al"), FOREIGN_RECORD_CONSUMER_APP)
        .expect("write selected entry module");
    write_generated_fixture(
        root,
        "types.al",
        FOREIGN_RECORD_CONSUMER_TYPES,
        "app::extract",
    );
}

#[test]
fn dependency_signature_accepts_a_foreign_nominal_record_in_debug_and_release() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    let root = temporary.path();
    write_foreign_record_fixture(root);
    append_generated_acceptance(root, FOREIGN_RECORD_CONSUMER_ACCEPTANCE);
    run_generated_profiles(root, "foreign record in dependency signature");
    write_external_consumer(root, FOREIGN_RECORD_EXTERNAL_CONSUMER);
    run_external_consumer_profiles(root, "foreign record entry API");
}

const FOREIGN_RESULT_TYPES_SOURCE: &str = r#"agentlang 0.1;
module types;
record Box { amount: U64 }
enum Fault { Missing }
"#;

const FOREIGN_RESULT_SERVICE_SOURCE: &str = r#"agentlang 0.1;
module service;
fn add_amount(total: U64, value: types::Box) -> U64 !pure {
    @next: U64 = core::add(total, value.amount);
    return @next;
}
fn preserve(values: List<types::Box>) -> Result<types::Box, types::Fault> !pure {
    @amount: U64 = core::fold(values, 0u64, &add_amount);
    @boxed: types::Box = types::Box(@amount);
    @answer: Result<types::Box, types::Fault> = core::ok(@boxed);
    return @answer;
}
"#;

const FOREIGN_RESULT_APP_SOURCE: &str = r#"agentlang 0.1;
module app;
fn pass(values: List<types::Box>) -> Result<types::Box, types::Fault> !pure {
    return service::preserve(values);
}
"#;

const FOREIGN_RESULT_EXTERNAL_CONSUMER: &str = r#"use agentlang_generated::{
    pass, __agentlang_records_7479706573, __agentlang_types_7479706573,
};

fn main() {
    let payloads = vec![
        __agentlang_records_7479706573::Box { amount: 19 },
        __agentlang_records_7479706573::Box { amount: 23 },
    ];
    match pass(payloads) {
        Ok(boxed) => assert_eq!(boxed.amount, 42),
        Err(__agentlang_types_7479706573::Fault::Missing) => {
            panic!("unexpected generated domain error")
        }
    }
}
"#;

#[test]
fn dependency_results_preserve_foreign_nominal_types_in_debug_and_release() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    let root = temporary.path();
    let source_dir = root.join("src");
    fs::create_dir_all(&source_dir).expect("create AgentLang source directory");
    fs::write(source_dir.join("service.al"), FOREIGN_RESULT_SERVICE_SOURCE)
        .expect("write Result dependency module");
    fs::write(source_dir.join("app.al"), FOREIGN_RESULT_APP_SOURCE)
        .expect("write selected entry module");
    write_generated_fixture(root, "types.al", FOREIGN_RESULT_TYPES_SOURCE, "app::pass");
    run_generated_profiles(root, "foreign nominal Result payload");
    write_external_consumer(root, FOREIGN_RESULT_EXTERNAL_CONSUMER);
    run_external_consumer_profiles(root, "foreign nominal Result API");
}

#[test]
fn cross_module_record_fields_include_transitive_record_module_in_debug_and_release() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    let source_dir = temporary.path().join("src");
    fs::create_dir(&source_dir).expect("create AgentLang source directory");
    fs::write(
        temporary.path().join("AgentLang.toml"),
        r#"[project]
language = "0.1"
sources = ["src"]
"#,
    )
    .expect("write project manifest");
    fs::write(
        source_dir.join("leaf.al"),
        r#"agentlang 0.1;
module leaf;
record Counter { amount: U64 }
"#,
    )
    .expect("write transitive record module");
    fs::write(
        source_dir.join("container.al"),
        r#"agentlang 0.1;
module container;
record Box { counter: leaf::Counter }
"#,
    )
    .expect("write container record module");
    fs::write(
        source_dir.join("app.al"),
        r#"agentlang 0.1;
module app;
fn extract(value: container::Box) -> U64 !pure {
    return value.counter.amount;
}
"#,
    )
    .expect("write entry module");

    let generated = compile_debug(temporary.path(), "app::extract")
        .expect("lower a record with a transitively referenced record field");
    generated
        .write_to(temporary.path())
        .expect("write generated Cargo project");
    let lib_path = temporary.path().join("src/lib.rs");
    let mut lib = OpenOptions::new()
        .append(true)
        .open(&lib_path)
        .expect("open generated library for acceptance test");
    writeln!(
        lib,
        r#"
#[cfg(test)]
mod generated_acceptance {{
    use super::{{extract, __agentlang_records_636f6e7461696e6572, __agentlang_records_6c656166}};

    #[test]
    fn nested_cross_module_records_are_executable() {{
        let nested = __agentlang_records_6c656166::Counter {{ amount: 42 }};
        let outer = __agentlang_records_636f6e7461696e6572::Box {{ counter: nested }};
        assert_eq!(extract(outer), 42);
    }}
}}
"#
    )
    .expect("append nested record acceptance test");

    for profile in ["debug", "release"] {
        let mut command = Command::new("cargo");
        command
            .arg("test")
            .arg("--offline")
            .arg("--manifest-path")
            .arg(temporary.path().join("Cargo.toml"))
            .env("CARGO_TARGET_DIR", temporary.path().join(profile));
        if profile == "release" {
            command.arg("--release");
        }
        let output = command.output().expect("run generated Cargo project");
        assert!(
            output.status.success(),
            "generated nested-record {profile} project failed:\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn cross_module_record_with_enum_and_result_fields_executes_in_debug_and_release() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    let source_dir = temporary.path().join("src");
    fs::create_dir(&source_dir).expect("create AgentLang source directory");
    fs::write(
        temporary.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.1\"\nsources = [\"src\"]\n",
    )
    .expect("write project manifest");
    fs::write(
        source_dir.join("types.al"),
        r#"agentlang 0.1;
module types;
enum Phase { Ready, Failed }
record Envelope { phase: Phase, outcome: Result<U64, U64> }
fn wrap(value: U64) -> Envelope !pure {
    @phase: Phase = Phase::Ready();
    @outcome: Result<U64, U64> = core::ok(value);
    @envelope: Envelope = Envelope(@phase, @outcome);
    return @envelope;
}
fn is_ready(value: Phase) -> Bool !pure {
    @ready: Phase = Phase::Ready();
    @matches: Bool = core::eq(value, @ready);
    return @matches;
}
"#,
    )
    .expect("write dependency record module");
    fs::write(
        source_dir.join("app.al"),
        r#"agentlang 0.1;
module app;
fn accept(value: U64) -> U64 !pure {
    return value;
}
fn reject(error: U64) -> U64 !pure {
    @fallback: U64 = core::add(error, 1u64);
    return @fallback;
}
fn validate(value: U64) -> Bool !pure {
    @envelope: types::Envelope = types::wrap(value);
    @phase_matches: Bool = types::is_ready(@envelope.phase);
    @payload: U64 = core::case_result(@envelope.outcome, &accept, &reject);
    @payload_matches: Bool = core::eq(@payload, value);
    @valid: Bool = core::and(@phase_matches, @payload_matches);
    return @valid;
}
"#,
    )
    .expect("write entry module");

    let generated = compile_debug(temporary.path(), "app::validate")
        .expect("lower cross-module record with enum and Result fields");
    generated
        .write_to(temporary.path())
        .expect("write generated Cargo project");
    let lib_path = temporary.path().join("src/lib.rs");
    let mut lib = OpenOptions::new()
        .append(true)
        .open(&lib_path)
        .expect("open generated library for acceptance test");
    writeln!(
        lib,
        r#"
#[cfg(test)]
mod generated_acceptance {{
    use super::validate;

    #[test]
    fn cross_module_mixed_nominal_fields_remain_typed() {{
        assert!(validate(42));
    }}
}}
"#
    )
    .expect("append mixed-field record acceptance test");

    for profile in ["debug", "release"] {
        let mut command = Command::new("cargo");
        command
            .arg("test")
            .arg("--offline")
            .arg("--manifest-path")
            .arg(temporary.path().join("Cargo.toml"))
            .env("CARGO_TARGET_DIR", temporary.path().join(profile));
        if profile == "release" {
            command.arg("--release");
        }
        let output = command.output().expect("run generated Cargo project");
        assert!(
            output.status.success(),
            "generated mixed-field record {profile} project failed:\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn map_preserves_empty_order_and_duplicate_elements_in_debug_and_release() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    let source = temporary.path().join("mapping.al");
    fs::write(
        &source,
        r#"agentlang 0.1;
module mapping;
fn double(item: U64) -> U64 !pure {
    @doubled: U64 = core::mul(item, 2u64);
    return @doubled;
}
fn map_values(items: List<U64>) -> List<U64> !pure {
    @mapped: List<U64> = core::map(items, &double);
    return @mapped;
}
"#,
    )
    .expect("write map source");

    let generated = compile_debug(&source, "mapping::map_values").expect("lower ordered list map");
    generated
        .write_to(temporary.path())
        .expect("write generated Cargo project");
    let lib_path = temporary.path().join("src/lib.rs");
    let mut lib = OpenOptions::new()
        .append(true)
        .open(&lib_path)
        .expect("open generated library for acceptance test");
    writeln!(
        lib,
        r#"
#[cfg(test)]
mod generated_acceptance {{
    use super::map_values;

    #[test]
    fn map_preserves_empty_order_and_duplicate_elements() {{
        assert_eq!(map_values(vec![]), Vec::<u64>::new());
        assert_eq!(map_values(vec![4, 1, 4]), vec![8, 2, 8]);
    }}
}}
"#
    )
    .expect("append map acceptance test");

    for profile in ["debug", "release"] {
        let mut command = Command::new("cargo");
        command
            .arg("test")
            .arg("--offline")
            .arg("--manifest-path")
            .arg(temporary.path().join("Cargo.toml"))
            .env("CARGO_TARGET_DIR", temporary.path().join(profile));
        if profile == "release" {
            command.arg("--release");
        }
        let output = command.output().expect("run generated Cargo project");
        assert!(
            output.status.success(),
            "generated map {profile} project failed:\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn iterate_while_return_call_emits_runtime_support_in_debug_and_release() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    let source = temporary.path().join("countdown.al");
    fs::write(
        &source,
        r#"agentlang 0.1;
module countdown;
fn active(state: U64) -> Bool !pure {
    @active: Bool = core::gt(state, 0u64);
    return @active;
}
fn step(state: U64) -> U64 !pure {
    @next: U64 = core::sub(state, 1u64);
    return @next;
}
fn run(start: U64) -> U64 !pure {
    return core::iterate_while(start, &active, &step);
}
"#,
    )
    .expect("write iterate_while source");

    let generated = compile_debug(&source, "countdown::run")
        .expect("lower iterate_while in a function return expression");
    generated
        .write_to(temporary.path())
        .expect("write generated Cargo project");
    let lib_path = temporary.path().join("src/lib.rs");
    let mut lib = OpenOptions::new()
        .append(true)
        .open(&lib_path)
        .expect("open generated library for acceptance tests");
    writeln!(
        lib,
        r#"
#[cfg(test)]
mod generated_acceptance {{
    use super::run;

    #[test]
    fn return_call_iterates_until_the_predicate_is_false() {{
        assert_eq!(run(4), 0);
        assert_eq!(run(0), 0);
    }}
}}
"#
    )
    .expect("append generated iterate_while acceptance test");

    for profile in ["debug", "release"] {
        let mut command = Command::new("cargo");
        command
            .arg("test")
            .arg("--offline")
            .arg("--manifest-path")
            .arg(temporary.path().join("Cargo.toml"))
            .env("CARGO_TARGET_DIR", temporary.path().join(profile));
        if profile == "release" {
            command.arg("--release");
        }
        let output = command.output().expect("run generated Cargo project");
        assert!(
            output.status.success(),
            "generated iterate_while return-call {profile} project failed:
{}
{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn enum_tags_generate_and_execute_in_debug_and_release() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    let source = temporary.path().join("status.al");
    fs::write(
        &source,
        r#"agentlang 0.1;
module status;
enum Status { Ready, Failed }
fn normalize(value: Status) -> Status !pure {
    return value;
}
fn is_ready(value: Status) -> Bool !pure {
    @normalized: Status = normalize(value);
    @ready: Status = Status::Ready();
    @matches: Bool = core::eq(@normalized, @ready);
    return @matches;
}
"#,
    )
    .expect("write enum source");

    let generated = compile_debug(&source, "status::is_ready")
        .expect("lower enum type, tags, function calls and equality");
    generated
        .write_to(temporary.path())
        .expect("write generated Cargo project");

    let lib_path = temporary.path().join("src/lib.rs");
    let mut lib = OpenOptions::new()
        .append(true)
        .open(&lib_path)
        .expect("open generated library for acceptance tests");
    writeln!(
        lib,
        r#"
#[cfg(test)]
mod generated_acceptance {{
    use super::{{is_ready, Status}};

    #[test]
    fn enum_tags_round_trip_through_generated_functions() {{
        assert!(is_ready(Status::Ready));
        assert!(!is_ready(Status::Failed));
    }}
}}
"#
    )
    .expect("append generated acceptance test");

    for profile in ["debug", "release"] {
        let mut command = Command::new("cargo");
        command
            .arg("test")
            .arg("--offline")
            .arg("--manifest-path")
            .arg(temporary.path().join("Cargo.toml"))
            .env("CARGO_TARGET_DIR", temporary.path().join(profile));
        if profile == "release" {
            command.arg("--release");
        }
        let output = command.output().expect("run generated Cargo project");
        assert!(
            output.status.success(),
            "generated {profile} project failed:\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

const FOREIGN_ENUM_ENTRY_TYPES_SOURCE: &str = r#"agentlang 0.1;
module types;
enum Status { Ready, Failed }
fn is_ready(enum_status: Status) -> Bool !pure {
    @ready: Status = Status::Ready();
    @matches: Bool = core::eq(enum_status, @ready);
    return @matches;
}
"#;

const FOREIGN_ENUM_ENTRY_APP: &str = r#"agentlang 0.1;
module app;
fn classify(status: types::Status) -> Bool !pure {
    @ready: Bool = types::is_ready(status);
    return @ready;
}
"#;

const FOREIGN_ENUM_ENTRY_ACCEPTANCE: &str = r#"
#[cfg(test)]
mod generated_acceptance {
    use super::{__agentlang_types_7479706573, classify};

    #[test]
    fn foreign_enum_entry_arguments_keep_their_module_identity() {
        assert!(classify(__agentlang_types_7479706573::Status::Ready));
        assert!(!classify(__agentlang_types_7479706573::Status::Failed));
    }
}
"#;

const FOREIGN_ENUM_EXTERNAL_CONSUMER: &str = r#"use agentlang_generated::{
    __agentlang_types_7479706573::Status, classify,
};

fn main() {
    assert!(classify(Status::Ready));
    assert!(!classify(Status::Failed));
}
"#;

#[test]
fn foreign_enum_entry_arguments_execute_in_debug_and_release() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    fs::create_dir_all(temporary.path().join("src")).expect("create AgentLang source directory");
    fs::write(temporary.path().join("src/app.al"), FOREIGN_ENUM_ENTRY_APP)
        .expect("write entry module");
    write_generated_fixture(
        temporary.path(),
        "types.al",
        FOREIGN_ENUM_ENTRY_TYPES_SOURCE,
        "app::classify",
    );
    append_generated_acceptance(temporary.path(), FOREIGN_ENUM_ENTRY_ACCEPTANCE);
    run_generated_profiles(temporary.path(), "foreign enum entry argument");
    write_external_consumer(temporary.path(), FOREIGN_ENUM_EXTERNAL_CONSUMER);
    run_external_consumer_profiles(temporary.path(), "foreign enum entry API");
}

const NESTED_FOREIGN_ENUM_ENTRY_TYPES_SOURCE: &str = r#"agentlang 0.1;
module types;
enum Fault { Missing }
"#;

const NESTED_FOREIGN_ENUM_ENTRY_APP: &str = r#"agentlang 0.1;
module app;
fn list_length(numbers: List<U64>) -> Nat !pure {
    @length: Nat = core::len(numbers);
    return @length;
}
fn fallback(fault: types::Fault) -> Nat !pure {
    return 340282366920938463463374607431768211456n;
}
fn count(outcome: Result<List<U64>, types::Fault>) -> Nat !pure {
    @length: Nat = core::case_result(outcome, &list_length, &fallback);
    return @length;
}
"#;

const NESTED_FOREIGN_ENUM_ENTRY_ACCEPTANCE: &str = r#"
#[cfg(test)]
mod generated_acceptance {
    use super::{Nat, __agentlang_types_7479706573, count};

    #[test]
    fn nested_foreign_enum_payload_type_remains_qualified() {
        assert_eq!(count(Ok(vec![3, 5, 8])), Nat::from(3_usize));
        assert_eq!(
            count(Err(__agentlang_types_7479706573::Fault::Missing)),
            Nat { limbs: vec![0, 0, 0, 0, 1] }
        );
    }

    fn invoke_host(input: &[u8]) -> (i32, usize, [u8; 128]) {
        let mut output = [0_u8; 128];
        let mut output_len = 0;
        let status = unsafe {
            crate::__agentlang_host_abi_v1::agentlang_entrypoint_v1(
                input.as_ptr(), input.len(), output.as_mut_ptr(), output.len(), &mut output_len,
            )
        };
        (status, output_len, output)
    }

    #[test]
    fn host_abi_maps_nested_result_enum_list_and_nat_values() {
        let (status, length, output) = invoke_host(b"{\"args\":[{\"Ok\":[\"3\",\"5\",\"8\"]}]}");
        assert_eq!(status, 0);
        assert_eq!(&output[..length], b"\"3\"");

        let (status, length, output) = invoke_host(b"{\"args\":[{\"Err\":{\"tag\":\"Missing\"}}]}");
        assert_eq!(status, 0);
        assert_eq!(
            &output[..length],
            b"\"340282366920938463463374607431768211456\""
        );
    }
}
"#;

const HOST_ABI_PANIC_SOURCE: &str = r#"agentlang 0.1;
module panic_boundary;
fn fail(value: U64) -> U64 !pure {
    @remainder: U64 = core::rem(value, 0u64);
    return @remainder;
}
"#;

const HOST_ABI_PANIC_ACCEPTANCE: &str = r###"
#[cfg(test)]
mod generated_acceptance {
    #[test]
    fn host_abi_converts_entry_panics_to_status_three() {
        let input = br#"{"args":["1"]}"#;
        let mut output = [0_u8; 32];
        let mut output_len = 99;
        let status = unsafe {
            crate::__agentlang_host_abi_v1::agentlang_entrypoint_v1(
                input.as_ptr(), input.len(), output.as_mut_ptr(), output.len(), &mut output_len,
            )
        };
        assert_eq!(status, 3);
        assert_eq!(output_len, 0);
    }
}
"###;

#[test]
fn host_abi_catches_entry_panics_in_debug_and_release() {
    let temporary = tempfile::tempdir().expect("create temporary host ABI panic project");
    write_generated_fixture(
        temporary.path(),
        "panic.al",
        HOST_ABI_PANIC_SOURCE,
        "panic_boundary::fail",
    );
    append_generated_acceptance(temporary.path(), HOST_ABI_PANIC_ACCEPTANCE);
    run_generated_profiles(temporary.path(), "host ABI panic boundary");
}

const HOST_ABI_WIRE_TYPES_SOURCE: &str = r#"agentlang 0.1;
module wire;
enum State { Ready, Failed }
record Packet { count: Nat, active: Bool, values: List<U64>, state: State }
fn echo_result(input: Result<Packet, State>) -> Result<Packet, State> !pure {
    return input;
}
"#;

const HOST_ABI_WIRE_TYPES_ACCEPTANCE: &str = r###"
#[cfg(test)]
mod generated_acceptance {
    #[test]
    fn host_abi_round_trips_all_supported_wire_shapes() {
        let input = br#"{"args":[{"Ok":{"count":"340282366920938463463374607431768211456","active":true,"values":["0","18446744073709551615"],"state":{"tag":"Ready"}}}]}"#;
        let mut output = [0_u8; 512];
        let mut output_len = 0;
        let status = unsafe {
            crate::__agentlang_host_abi_v1::agentlang_entrypoint_v1(
                input.as_ptr(), input.len(), output.as_mut_ptr(), output.len(), &mut output_len,
            )
        };
        assert_eq!(status, 0);
        let returned: serde_json::Value = serde_json::from_slice(&output[..output_len]).unwrap();
        assert_eq!(returned, serde_json::json!({
            "Ok": {
                "count": "340282366920938463463374607431768211456",
                "active": true,
                "values": ["0", "18446744073709551615"],
                "state": {"tag": "Ready"}
            }
        }));

        let input = br#"{"args":[{"Err":{"tag":"Failed"}}]}"#;
        let status = unsafe {
            crate::__agentlang_host_abi_v1::agentlang_entrypoint_v1(
                input.as_ptr(), input.len(), output.as_mut_ptr(), output.len(), &mut output_len,
            )
        };
        assert_eq!(status, 0);
        let returned: serde_json::Value = serde_json::from_slice(&output[..output_len]).unwrap();
        assert_eq!(returned, serde_json::json!({"Err": {"tag": "Failed"}}));
    }
}
"###;

#[test]
fn host_abi_round_trips_nested_nominal_and_scalar_types_in_debug_and_release() {
    let temporary = tempfile::tempdir().expect("create temporary host ABI project");
    write_generated_fixture(
        temporary.path(),
        "wire.al",
        HOST_ABI_WIRE_TYPES_SOURCE,
        "wire::echo_result",
    );
    append_generated_acceptance(temporary.path(), HOST_ABI_WIRE_TYPES_ACCEPTANCE);
    run_generated_profiles(temporary.path(), "host ABI wire types");
}

#[test]
fn nested_foreign_enum_entry_argument_executes_in_debug_and_release() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    fs::create_dir_all(temporary.path().join("src")).expect("create AgentLang source directory");
    fs::write(
        temporary.path().join("src/app.al"),
        NESTED_FOREIGN_ENUM_ENTRY_APP,
    )
    .expect("write entry module");
    write_generated_fixture(
        temporary.path(),
        "types.al",
        NESTED_FOREIGN_ENUM_ENTRY_TYPES_SOURCE,
        "app::count",
    );
    append_generated_acceptance(temporary.path(), NESTED_FOREIGN_ENUM_ENTRY_ACCEPTANCE);
    run_generated_profiles(temporary.path(), "nested foreign enum entry argument");
}

#[test]
fn cross_module_enum_values_execute_in_debug_and_release() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    let source_dir = temporary.path().join("src");
    fs::create_dir(&source_dir).expect("create AgentLang source directory");
    fs::write(
        temporary.path().join("AgentLang.toml"),
        r#"[project]
language = "0.1"
sources = ["src"]
"#,
    )
    .expect("write project manifest");
    fs::write(
        source_dir.join("math.al"),
        r#"agentlang 0.1;
module math;
enum Status { Ready, Failed }
fn read_status() -> Status !pure {
    @value: Status = Status::Ready();
    return @value;
}
fn is_ready(value: Status) -> Bool !pure {
    @expected: Status = Status::Ready();
    @ready: Bool = core::eq(value, @expected);
    return @ready;
}
"#,
    )
    .expect("write dependency enum module");
    fs::write(
        source_dir.join("app.al"),
        r#"agentlang 0.1;
module app;
fn run() -> Bool !pure {
    @status: math::Status = math::read_status();
    @ready: Bool = math::is_ready(@status);
    return @ready;
}
"#,
    )
    .expect("write entry module");

    let generated = compile_debug(temporary.path(), "app::run")
        .expect("lower enum values passed through cross-module calls");
    generated
        .write_to(temporary.path())
        .expect("write generated Cargo project");

    let lib_path = temporary.path().join("src/lib.rs");
    let mut lib = OpenOptions::new()
        .append(true)
        .open(&lib_path)
        .expect("open generated library for acceptance test");
    writeln!(
        lib,
        r#"
#[cfg(test)]
mod generated_acceptance {{
    use super::run;

    #[test]
    fn enum_value_crosses_module_boundaries() {{
        assert!(run());
    }}
}}
"#
    )
    .expect("append generated enum boundary acceptance test");

    for profile in ["debug", "release"] {
        let mut command = Command::new("cargo");
        command
            .arg("test")
            .arg("--offline")
            .arg("--manifest-path")
            .arg(temporary.path().join("Cargo.toml"))
            .env("CARGO_TARGET_DIR", temporary.path().join(profile));
        if profile == "release" {
            command.arg("--release");
        }
        let output = command.output().expect("run generated Cargo project");
        assert!(
            output.status.success(),
            "generated cross-module enum {profile} project failed:\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn rustc_diagnostic_line_maps_to_agentlang_source_node() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    let source = temporary.path().join("arithmetic.al");
    fs::write(
        &source,
        r#"agentlang 0.1;
module arithmetic;
fn run(value: U64) -> U64 !pure {
    @doubled: U64 = core::mul(value, 2u64);
    return @doubled;
}
"#,
    )
    .expect("write source for compiler diagnostic mapping");

    let generated = compile_debug(&source, "arithmetic::run")
        .expect("lower arithmetic graph before injecting a Rust compiler error");
    let mapped_line = generated
        .source_map
        .iter()
        .find(|entry| entry.node_id == "doubled")
        .expect("generated node source-map entry")
        .generated_line;
    let generated_dir = temporary.path().join("generated");
    generated
        .write_to(&generated_dir)
        .expect("write generated Cargo project");
    let mut lines = generated.lib_rs.lines().collect::<Vec<_>>();
    lines[mapped_line - 1] = "    let doubled: u64 = __agentlang_missing_symbol;";
    fs::write(generated_dir.join("src/lib.rs"), lines.join("\n") + "\n")
        .expect("inject one compiler error into a mapped generated line");

    let output = Command::new("cargo")
        .arg("check")
        .arg("--offline")
        .arg("--message-format=json")
        .arg("--manifest-path")
        .arg(generated_dir.join("Cargo.toml"))
        .env(
            "CARGO_TARGET_DIR",
            temporary.path().join("generated-target"),
        )
        .output()
        .expect("compile generated Rust and capture machine-readable diagnostics");
    assert!(
        !output.status.success(),
        "injected Rust error unexpectedly compiled"
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let diagnostic = stdout
        .lines()
        .find(|line| {
            serde_json::from_str::<serde_json::Value>(line)
                .ok()
                .is_some_and(|value| {
                    value["reason"] == "compiler-message" && value["message"]["level"] == "error"
                })
        })
        .expect("Cargo JSON compiler error message");
    let mapped = generated
        .map_rustc_diagnostic(diagnostic)
        .expect("map generated Rust line back to its AgentLang node");
    assert_eq!(mapped.module, "arithmetic");
    assert_eq!(mapped.function, "run");
    assert_eq!(mapped.node_id, "doubled");
    assert_eq!(mapped.source_span.line_start, 4);
}

#[test]
fn nat_addition_preserves_carry_beyond_u128_in_debug_and_release() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    let source = temporary.path().join("naturals.al");
    fs::write(
        &source,
        r#"agentlang 0.1;
module naturals;
fn add(left: Nat, right: Nat) -> Nat !pure {
    @sum: Nat = core::add(left, right);
    return @sum;
}
"#,
    )
    .expect("write Nat addition source");

    let generated =
        compile_debug(&source, "naturals::add").expect("lower an unbounded Nat addition graph");
    generated
        .write_to(temporary.path())
        .expect("write generated Cargo project");

    let lib_path = temporary.path().join("src/lib.rs");
    let mut lib = OpenOptions::new()
        .append(true)
        .open(&lib_path)
        .expect("open generated library for acceptance tests");
    writeln!(
        lib,
        r#"
#[cfg(test)]
mod generated_acceptance {{
    use super::{{add, Nat}};

    #[test]
    fn addition_carries_beyond_128_bits() {{
        let high = Nat {{ limbs: vec![u32::MAX; 4] }};
        assert_eq!(
            add(high, Nat::from(1_usize)),
            Nat {{ limbs: vec![0, 0, 0, 0, 1] }}
        );
    }}
}}
"#
    )
    .expect("append generated Nat acceptance test");

    for profile in ["debug", "release"] {
        let mut command = Command::new("cargo");
        command
            .arg("test")
            .arg("--offline")
            .arg("--manifest-path")
            .arg(temporary.path().join("Cargo.toml"))
            .env("CARGO_TARGET_DIR", temporary.path().join(profile));
        if profile == "release" {
            command.arg("--release");
        }
        let output = command.output().expect("run generated Cargo project");
        assert!(
            output.status.success(),
            "generated {profile} project failed:\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn nested_nat_addition_generates_runtime_support_in_debug_and_release() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    let source = temporary.path().join("naturals.al");
    fs::write(
        &source,
        r#"agentlang 0.1;
module naturals;
fn sums_are_commutative(left: Nat, right: Nat) -> Bool !pure {
    @same: Bool = core::eq(core::add(left, right), core::add(right, left));
    return @same;
}
"#,
    )
    .expect("write nested Nat addition source");

    let generated = compile_debug(&source, "naturals::sums_are_commutative")
        .expect("lower nested Nat additions");
    generated
        .write_to(temporary.path())
        .expect("write generated Cargo project");

    let lib_path = temporary.path().join("src/lib.rs");
    let mut lib = OpenOptions::new()
        .append(true)
        .open(&lib_path)
        .expect("open generated library for acceptance tests");
    writeln!(
        lib,
        r#"
#[cfg(test)]
mod generated_acceptance {{
    use super::{{sums_are_commutative, Nat}};

    #[test]
    fn nested_additions_have_the_same_exact_value() {{
        let large = Nat {{ limbs: vec![u32::MAX, u32::MAX] }};
        assert!(sums_are_commutative(large, Nat::from(1_usize)));
    }}
}}
"#
    )
    .expect("append generated nested Nat acceptance test");

    for profile in ["debug", "release"] {
        let mut command = Command::new("cargo");
        command
            .arg("test")
            .arg("--offline")
            .arg("--manifest-path")
            .arg(temporary.path().join("Cargo.toml"))
            .env("CARGO_TARGET_DIR", temporary.path().join(profile));
        if profile == "release" {
            command.arg("--release");
        }
        let output = command.output().expect("run generated Cargo project");
        assert!(
            output.status.success(),
            "generated {profile} project failed:\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn reachable_cross_module_enums_with_same_names_lower_without_collisions() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    let source_dir = temporary.path().join("src");
    fs::create_dir(&source_dir).expect("create AgentLang source directory");
    fs::write(
        temporary.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.1\"\nsources = [\"src\"]\n",
    )
    .expect("write project manifest");
    fs::write(
        source_dir.join("first.al"),
        "agentlang 0.1;\nmodule first;\nenum Status { Ready, Failed }\nfn is_ready() -> Bool !pure {\n    @status: Status = Status::Ready();\n    @expected: Status = Status::Ready();\n    @ready: Bool = core::eq(@status, @expected);\n    return @ready;\n}\n",
    )
    .expect("write first enum module");
    fs::write(
        source_dir.join("second.al"),
        "agentlang 0.1;\nmodule second;\nenum Status { Hot, Cold }\nfn is_hot() -> Bool !pure {\n    @status: Status = Status::Hot();\n    @expected: Status = Status::Hot();\n    @hot: Bool = core::eq(@status, @expected);\n    return @hot;\n}\n",
    )
    .expect("write second enum module");
    fs::write(
        source_dir.join("app.al"),
        "agentlang 0.1;\nmodule app;\nfn run() -> Bool !pure {\n    @ready: Bool = first::is_ready();\n    @hot: Bool = second::is_hot();\n    @both: Bool = core::and(@ready, @hot);\n    return @both;\n}\n",
    )
    .expect("write entry module");

    let generated = compile_debug(temporary.path(), "app::run")
        .expect("lower reachable module-local enum operations");
    generated
        .write_to(temporary.path())
        .expect("write generated Cargo project");

    let lib_path = temporary.path().join("src/lib.rs");
    let mut lib = OpenOptions::new()
        .append(true)
        .open(&lib_path)
        .expect("open generated library for acceptance tests");
    writeln!(
        lib,
        r#"
#[cfg(test)]
mod generated_acceptance {{
    use super::run;

    #[test]
    fn both_module_local_enum_paths_execute() {{
        assert!(run());
    }}
}}
"#
    )
    .expect("append generated cross-module enum acceptance test");

    for profile in ["debug", "release"] {
        let mut command = Command::new("cargo");
        command
            .arg("test")
            .arg("--offline")
            .arg("--manifest-path")
            .arg(temporary.path().join("Cargo.toml"))
            .env("CARGO_TARGET_DIR", temporary.path().join(profile));
        if profile == "release" {
            command.arg("--release");
        }
        let output = command.output().expect("run generated Cargo project");
        assert!(
            output.status.success(),
            "generated {profile} project failed:\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn boolean_binary_operations_evaluate_both_operands_strictly_in_debug_and_release() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    let source = temporary.path().join("strict_logic.al");
    fs::write(
        &source,
        r#"agentlang 0.1;
module strict_logic;
fn and_case() -> Bool !pure {
    return core::and(false, core::eq(core::rem(1u64, 0u64), 0u64));
}
fn or_case() -> Bool !pure {
    return core::or(true, core::eq(core::rem(1u64, 0u64), 0u64));
}
fn implies_case() -> Bool !pure {
    return core::implies(true, core::eq(core::rem(1u64, 0u64), 0u64));
}
"#,
    )
    .expect("write strict boolean fixture");

    for (entry, function) in [
        ("strict_logic::and_case", "and_case"),
        ("strict_logic::or_case", "or_case"),
        ("strict_logic::implies_case", "implies_case"),
    ] {
        let project = temporary.path().join(function);
        let generated = compile_debug(&source, entry)
            .unwrap_or_else(|error| panic!("lower strict boolean operation {function}: {error}"));
        generated
            .write_to(&project)
            .expect("write generated Cargo project");
        let lib_path = project.join("src/lib.rs");
        let mut lib = OpenOptions::new()
            .append(true)
            .open(&lib_path)
            .expect("open generated library for strictness acceptance test");
        writeln!(
            lib,
            r#"
#[cfg(test)]
mod generated_acceptance {{
    use super::{{{function}}};

    #[test]
    fn boolean_operator_evaluates_the_second_operand() {{
        assert!(std::panic::catch_unwind({function}).is_err());
    }}
}}
"#
        )
        .expect("append strict boolean acceptance test");

        for profile in ["debug", "release"] {
            let mut command = Command::new("cargo");
            command
                .arg("test")
                .arg("--offline")
                .arg("--manifest-path")
                .arg(project.join("Cargo.toml"))
                .env("CARGO_TARGET_DIR", project.join(profile));
            if profile == "release" {
                command.arg("--release");
            }
            let output = command.output().expect("run generated Cargo project");
            assert!(
                output.status.success(),
                "generated strict-boolean {function} {profile} project failed:\n{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }
}

#[test]
fn strict_boolean_lowering_does_not_shadow_source_node_names() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    let source = temporary.path().join("strict_logic.al");
    fs::write(
        &source,
        r#"agentlang 0.1;
module strict_logic;
fn shadowed_name() -> Bool !pure {
    @__agentlang_left_operand: Bool = core::eq(1u64, 2u64);
    return core::and(true, @__agentlang_left_operand);
}
"#,
    )
    .expect("write strict boolean name fixture");

    let project = temporary.path().join("generated");
    let generated = compile_debug(&source, "strict_logic::shadowed_name")
        .expect("lower strict boolean operation with colliding node name");
    generated
        .write_to(&project)
        .expect("write generated Cargo project");
    let lib_path = project.join("src/lib.rs");
    let mut lib = OpenOptions::new()
        .append(true)
        .open(&lib_path)
        .expect("open generated library for name-collision acceptance test");
    writeln!(
        lib,
        r#"
#[cfg(test)]
mod generated_acceptance {{
    use super::shadowed_name;

    #[test]
    fn source_node_with_temporary_name_keeps_its_value() {{
        assert!(!shadowed_name());
    }}
}}
"#
    )
    .expect("append generated name-collision acceptance test");

    for profile in ["debug", "release"] {
        let mut command = Command::new("cargo");
        command
            .arg("test")
            .arg("--offline")
            .arg("--manifest-path")
            .arg(project.join("Cargo.toml"))
            .env("CARGO_TARGET_DIR", project.join(profile));
        if profile == "release" {
            command.arg("--release");
        }
        let output = command.output().expect("run generated Cargo project");
        assert!(
            output.status.success(),
            "generated strict-boolean name-collision {profile} project failed:\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn checked_arithmetic_returns_result_on_boundary_cases_in_debug_and_release() {
    let temporary = tempfile::tempdir().expect("create temporary test root");
    let cases = [
        ("checked_add", "u64::MAX, 1", "4, 6", "10"),
        ("checked_sub", "1, 2", "8, 3", "5"),
        ("checked_mul", "u64::MAX, 2", "6, 7", "42"),
    ];

    for (operation, failure_args, success_args, expected) in cases {
        let project = temporary.path().join(operation);
        let source_dir = project.join("src");
        fs::create_dir_all(&source_dir).expect("create AgentLang source directory");
        fs::write(
            project.join("AgentLang.toml"),
            "[project]\nlanguage = \"0.1\"\nsources = [\"src\"]\n",
        )
        .expect("write project manifest");
        fs::write(
            source_dir.join("arithmetic.al"),
            format!(
                "agentlang 0.1;\nmodule arithmetic;\nfn run(left: U64, right: U64) -> Result<U64, Unit> !pure {{\n    @checked: Result<U64, Unit> = core::{operation}(left, right);\n    return @checked;\n}}\n"
            ),
        )
        .expect("write checked arithmetic source");
        let generated = compile_debug(&project, "arithmetic::run")
            .expect("lower checked arithmetic as a Result");
        generated
            .write_to(&project)
            .expect("write generated Cargo project");

        let lib_path = project.join("src/lib.rs");
        let mut lib = OpenOptions::new()
            .append(true)
            .open(&lib_path)
            .expect("open generated library for acceptance tests");
        let acceptance = format!(
            r#"
#[cfg(test)]
mod generated_acceptance {{
    use super::run;

    #[test]
    fn overflow_or_underflow_is_returned_as_err() {{
        assert_eq!(run({failure_args}), Err(()));
    }}

    #[test]
    fn valid_arithmetic_returns_the_exact_value() {{
        assert_eq!(run({success_args}), Ok({expected}));
    }}
}}
"#
        );
        lib.write_all(acceptance.as_bytes())
            .expect("append generated arithmetic acceptance tests");

        for profile in ["debug", "release"] {
            let mut command = Command::new("cargo");
            command
                .arg("test")
                .arg("--offline")
                .arg("--manifest-path")
                .arg(project.join("Cargo.toml"))
                .env("CARGO_TARGET_DIR", project.join(profile));
            if profile == "release" {
                command.arg("--release");
            }
            let output = command.output().expect("run generated Cargo project");
            assert!(
                output.status.success(),
                "generated {operation} {profile} project failed:\n{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }
}

#[test]
fn nat_subtraction_borrows_across_limbs_and_rejects_underflow() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    let source_dir = temporary.path().join("src");
    fs::create_dir_all(&source_dir).expect("create AgentLang source directory");
    fs::write(
        temporary.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.1\"\nsources = [\"src\"]\n",
    )
    .expect("write project manifest");
    fs::write(
        source_dir.join("naturals.al"),
        "agentlang 0.1;\nmodule naturals;\nfn subtract(left: Nat, right: Nat) -> Nat !pure {\n    @difference: Nat = core::sub(left, right);\n    return @difference;\n}\n",
    )
    .expect("write Nat subtraction source");
    let generated =
        compile_debug(temporary.path(), "naturals::subtract").expect("lower exact Nat subtraction");
    generated
        .write_to(temporary.path())
        .expect("write generated Cargo project");

    let lib_path = temporary.path().join("src/lib.rs");
    let mut lib = OpenOptions::new()
        .append(true)
        .open(&lib_path)
        .expect("open generated library for acceptance tests");
    writeln!(
        lib,
        r#"
#[cfg(test)]
mod generated_acceptance {{
    use super::{{subtract, Nat}};

    #[test]
    fn subtraction_borrows_across_limbs_and_normalizes_zero() {{
        assert_eq!(
            subtract(Nat {{ limbs: vec![0, 1] }}, Nat::from(1_usize)),
            Nat {{ limbs: vec![u32::MAX] }}
        );
        assert_eq!(
            subtract(Nat {{ limbs: vec![0, 0, 0, 0, 1] }}, Nat::from(1_usize)),
            Nat {{ limbs: vec![u32::MAX; 4] }}
        );
        assert_eq!(subtract(Nat::from(42_usize), Nat::from(42_usize)), Nat::from(0_usize));
    }}

    #[test]
    fn subtraction_underflow_is_a_contract_violation() {{
        assert!(std::panic::catch_unwind(|| subtract(Nat::from(0_usize), Nat::from(1_usize))).is_err());
    }}
}}
"#
    )
    .expect("append generated Nat subtraction acceptance tests");

    for profile in ["debug", "release"] {
        let mut command = Command::new("cargo");
        command
            .arg("test")
            .arg("--offline")
            .arg("--manifest-path")
            .arg(temporary.path().join("Cargo.toml"))
            .env("CARGO_TARGET_DIR", temporary.path().join(profile));
        if profile == "release" {
            command.arg("--release");
        }
        let output = command.output().expect("run generated Cargo project");
        assert!(
            output.status.success(),
            "generated Nat subtraction {profile} project failed:\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn nat_ordering_is_numeric_across_limbs_in_debug_and_release() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    let source_dir = temporary.path().join("src");
    fs::create_dir_all(&source_dir).expect("create AgentLang source directory");
    fs::write(
        temporary.path().join("AgentLang.toml"),
        "[project]\nlanguage = \"0.1\"\nsources = [\"src\"]\n",
    )
    .expect("write project manifest");
    fs::write(
        source_dir.join("naturals.al"),
        r#"agentlang 0.1;
module naturals;
record Comparisons { less: Bool, greater: Bool, at_most: Bool, at_least: Bool, equal: Bool }
fn compare(left: Nat, right: Nat) -> Comparisons !pure {
    @less: Bool = core::lt(left, right);
    @greater: Bool = core::gt(left, right);
    @at_most: Bool = core::le(left, right);
    @at_least: Bool = core::ge(left, right);
    @equal: Bool = core::eq(left, right);
    @result: Comparisons = Comparisons(@less, @greater, @at_most, @at_least, @equal);
    return @result;
}
"#,
    )
    .expect("write Nat comparison source");
    let generated =
        compile_debug(temporary.path(), "naturals::compare").expect("lower Nat comparisons");
    generated
        .write_to(temporary.path())
        .expect("write generated Cargo project");

    let lib_path = temporary.path().join("src/lib.rs");
    let mut lib = OpenOptions::new()
        .append(true)
        .open(&lib_path)
        .expect("open generated library for acceptance tests");
    writeln!(
        lib,
        r#"
#[cfg(test)]
mod generated_acceptance {{
    use super::{{compare, Comparisons, Nat}};

    #[test]
    fn compares_big_endian_magnitude_over_little_endian_limbs() {{
        let maximum_u64 = Nat {{ limbs: vec![u32::MAX, u32::MAX] }};
        let two_to_64 = Nat {{ limbs: vec![0, 0, 1] }};
        assert_eq!(compare(maximum_u64.clone(), two_to_64.clone()), Comparisons {{ less: true, greater: false, at_most: true, at_least: false, equal: false }});
        assert_eq!(compare(two_to_64.clone(), maximum_u64), Comparisons {{ less: false, greater: true, at_most: false, at_least: true, equal: false }});
        assert_eq!(compare(two_to_64.clone(), two_to_64), Comparisons {{ less: false, greater: false, at_most: true, at_least: true, equal: true }});
        let maximum_128 = Nat {{ limbs: vec![u32::MAX; 4] }};
        let two_to_128 = Nat {{ limbs: vec![0, 0, 0, 0, 1] }};
        let two_to_128_plus_one = Nat {{ limbs: vec![1, 0, 0, 0, 1] }};
        assert_eq!(compare(maximum_128, two_to_128.clone()), Comparisons {{ less: true, greater: false, at_most: true, at_least: false, equal: false }});
        assert_eq!(compare(two_to_128_plus_one, two_to_128.clone()), Comparisons {{ less: false, greater: true, at_most: false, at_least: true, equal: false }});
        assert_eq!(compare(two_to_128.clone(), two_to_128), Comparisons {{ less: false, greater: false, at_most: true, at_least: true, equal: true }});
    }}
}}
"#
    )
    .expect("append generated Nat comparison acceptance test");

    for profile in ["debug", "release"] {
        let mut command = Command::new("cargo");
        command
            .arg("test")
            .arg("--offline")
            .arg("--manifest-path")
            .arg(temporary.path().join("Cargo.toml"))
            .env("CARGO_TARGET_DIR", temporary.path().join(profile));
        if profile == "release" {
            command.arg("--release");
        }
        let output = command.output().expect("run generated Cargo project");
        assert!(
            output.status.success(),
            "generated Nat comparison {profile} project failed:\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn nat_multiplication_is_exact_beyond_u64_in_debug_and_release() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    let source_dir = temporary.path().join("src");
    fs::create_dir_all(&source_dir).expect("create AgentLang source directory");
    fs::write(
        temporary.path().join("AgentLang.toml"),
        r#"[project]
language = "0.1"
sources = ["src"]
"#,
    )
    .expect("write project manifest");
    fs::write(
        source_dir.join("naturals.al"),
        r#"agentlang 0.1;
module naturals;
fn multiply(left: Nat, right: Nat) -> Nat !pure {
    @product: Nat = core::mul(left, right);
    return @product;
}
"#,
    )
    .expect("write Nat multiplication source");
    let generated = compile_debug(temporary.path(), "naturals::multiply")
        .expect("lower exact Nat multiplication");
    generated
        .write_to(temporary.path())
        .expect("write generated Cargo project");

    let lib_path = temporary.path().join("src/lib.rs");
    let mut lib = OpenOptions::new()
        .append(true)
        .open(&lib_path)
        .expect("open generated library for acceptance tests");
    writeln!(
        lib,
        r#"
#[cfg(test)]
mod generated_acceptance {{
    use super::{{multiply, Nat}};

    #[test]
    fn multiplication_preserves_products_larger_than_u64() {{
        let largest_u64 = Nat {{ limbs: vec![u32::MAX, u32::MAX] }};
        assert_eq!(
            multiply(largest_u64.clone(), largest_u64),
            Nat {{ limbs: vec![1, 0, u32::MAX - 1, u32::MAX] }}
        );
    }}

    #[test]
    fn multiplication_handles_four_limb_operands() {{
        let maximum_128 = Nat {{ limbs: vec![u32::MAX; 4] }};
        assert_eq!(
            multiply(maximum_128.clone(), maximum_128),
            Nat {{ limbs: vec![1, 0, 0, 0, u32::MAX - 1, u32::MAX, u32::MAX, u32::MAX] }}
        );
    }}

    #[test]
    fn zero_product_is_normalized() {{
        assert_eq!(multiply(Nat::from(0_usize), Nat::from(123_usize)), Nat::from(0_usize));
    }}
}}
"#
    )
    .expect("append generated Nat multiplication acceptance tests");

    for profile in ["debug", "release"] {
        let mut command = Command::new("cargo");
        command
            .arg("test")
            .arg("--offline")
            .arg("--manifest-path")
            .arg(temporary.path().join("Cargo.toml"))
            .env("CARGO_TARGET_DIR", temporary.path().join(profile));
        if profile == "release" {
            command.arg("--release");
        }
        let output = command.output().expect("run generated Cargo project");
        assert!(
            output.status.success(),
            "generated Nat multiplication {profile} project failed:\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn nat_remainder_is_exact_beyond_u64_and_rejects_zero_divisor() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    let source_dir = temporary.path().join("src");
    fs::create_dir_all(&source_dir).expect("create AgentLang source directory");
    fs::write(
        temporary.path().join("AgentLang.toml"),
        r#"[project]
language = "0.1"
sources = ["src"]
"#,
    )
    .expect("write project manifest");
    fs::write(
        source_dir.join("naturals.al"),
        r#"agentlang 0.1;
module naturals;
fn remainder(left: Nat, right: Nat) -> Nat !pure {
    @remainder: Nat = core::rem(left, right);
    return @remainder;
}
"#,
    )
    .expect("write Nat remainder source");
    let generated =
        compile_debug(temporary.path(), "naturals::remainder").expect("lower exact Nat remainder");
    generated
        .write_to(temporary.path())
        .expect("write generated Cargo project");

    let lib_path = temporary.path().join("src/lib.rs");
    let mut lib = OpenOptions::new()
        .append(true)
        .open(&lib_path)
        .expect("open generated library for acceptance tests");
    writeln!(
        lib,
        r#"
#[cfg(test)]
mod generated_acceptance {{
    use super::{{remainder, Nat}};

    #[test]
    fn remainder_matches_large_and_divisor_larger_cases() {{
        let two_to_64 = Nat {{ limbs: vec![0, 0, 1] }};
        assert_eq!(remainder(two_to_64, Nat::from(3_usize)), Nat::from(1_usize));
        let above_128 = Nat {{ limbs: vec![12345, 0, 0, 0, 1] }};
        let above_64_divisor = Nat {{ limbs: vec![13, 0, 1] }};
        assert_eq!(remainder(above_128, above_64_divisor), Nat::from(12514_usize));
        assert_eq!(remainder(Nat::from(12_usize), Nat::from(13_usize)), Nat::from(12_usize));
        assert_eq!(remainder(Nat::from(0_usize), Nat::from(7_usize)), Nat::from(0_usize));
    }}

    #[test]
    fn zero_divisor_is_a_contract_violation() {{
        assert!(std::panic::catch_unwind(|| remainder(Nat::from(9_usize), Nat::from(0_usize))).is_err());
    }}
}}
"#
    )
    .expect("append generated Nat remainder acceptance tests");

    for profile in ["debug", "release"] {
        let mut command = Command::new("cargo");
        command
            .arg("test")
            .arg("--offline")
            .arg("--manifest-path")
            .arg(temporary.path().join("Cargo.toml"))
            .env("CARGO_TARGET_DIR", temporary.path().join(profile));
        if profile == "release" {
            command.arg("--release");
        }
        let output = command.output().expect("run generated Cargo project");
        assert!(
            output.status.success(),
            "generated Nat remainder {profile} project failed:\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn unreachable_opaque_record_does_not_block_compute_lowering() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    let source = temporary.path().join("request.al");
    fs::write(
        &source,
        r#"agentlang 0.1;
module request;
opaque Handle;
record Unused { handle: Handle }
fn run() -> U64 !pure { return 7u64; }
"#,
    )
    .expect("write AgentLang source");

    let generated = compile_debug(&source, "request::run")
        .expect("an unreachable opaque record must not block the selected entry");
    assert!(generated.lib_rs.contains("pub fn run() -> u64"));
    assert!(!generated.lib_rs.contains("Unused"));
    generated
        .write_to(temporary.path())
        .expect("write generated Cargo project");
    check_generated_project(temporary.path());
}

#[test]
fn intermediate_nat_operations_emit_the_required_runtime_type() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    let source = temporary.path().join("lengths.al");
    fs::write(
        &source,
        r#"agentlang 0.1;
module lengths;
fn left_is_shorter(left: List<U64>, right: List<U64>) -> Bool !pure {
    @shorter: Bool = core::lt(core::len(left), core::len(right));
    return @shorter;
}
"#,
    )
    .expect("write AgentLang source");

    let generated = compile_debug(&source, "lengths::left_is_shorter")
        .expect("lower a function with intermediate Nat values");
    generated
        .write_to(temporary.path())
        .expect("write generated Cargo project");
    check_generated_project(temporary.path());
}

#[test]
fn rust_backend_rejects_relational_regions_with_located_diagnostic() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    let source = temporary.path().join("domains.al");
    fs::write(
        &source,
        "agentlang 0.2;\nmodule domains;\n\nfn query() -> Unit !pure domain relational {\n    return unit;\n}\n",
    )
    .expect("write relational AgentLang source");

    let error = compile_project(&source, "domains::query", BuildProfile::Debug)
        .expect_err("the Rust backend must not lower a relational region");
    match error {
        al_rust::BackendError::Unsupported {
            target,
            reason,
            source_path,
            span,
        } => {
            assert_eq!(target, "domains::query");
            assert_eq!(reason, "the Rust backend lowers compute regions only");
            assert_eq!(source_path.as_deref(), Some(source.as_path()));
            assert_eq!(span.expect("source location").line_start, 4);
        }
        other => panic!("expected a located lowering error, got {other}"),
    }
}

#[test]
fn backend_request_lowers_checked_region_with_explicit_inputs() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    let source = temporary.path().join("request.al");
    fs::write(
        &source,
        "agentlang 0.1;\nmodule request;\nfn run() -> U64 !pure { return 7u64; }\n",
    )
    .expect("write AgentLang source");
    let project = al_core::load_project(&source).expect("load checked project");
    let snapshot = al_core::project_snapshot(&project).expect("snapshot checked project");
    let entry = al_core::FunctionAddress {
        module_path: "request".into(),
        function: "run".into(),
    };
    let region_address = al_core::RegionAddress {
        function: entry.clone(),
    };
    let region = snapshot
        .execution
        .regions
        .get(&region_address)
        .expect("checked compute region");
    let reachable =
        std::collections::BTreeSet::from([al_core::DeclarationAddress::Function(entry.clone())]);
    let generated = al_rust::lower_checked_region(al_rust::BackendRequest {
        project: &project,
        snapshot: &snapshot,
        checked_region: region.clone(),
        typed_bridge_contracts: Vec::new(),
        selected_entry: entry.clone(),
        reachable_declarations: reachable,
        profile: BuildProfile::Release,
    })
    .expect("lower explicit checked-region request");
    assert_eq!(generated.profile, BuildProfile::Release);
    assert!(generated.lib_rs.contains("pub fn run() -> u64"));
}

#[test]
fn backend_request_rejects_snapshot_not_matching_project() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    let source = temporary.path().join("request.al");
    fs::write(
        &source,
        "agentlang 0.1;\nmodule request;\nfn run() -> U64 !pure { return 7u64; }\n",
    )
    .expect("write AgentLang source");
    let project = al_core::load_project(&source).expect("load checked project");
    let snapshot = al_core::project_snapshot(&project).expect("snapshot checked project");
    let entry = al_core::FunctionAddress {
        module_path: "request".into(),
        function: "run".into(),
    };
    let region_address = al_core::RegionAddress {
        function: entry.clone(),
    };
    let region = snapshot
        .execution
        .regions
        .get(&region_address)
        .expect("checked compute region")
        .clone();
    let mut mismatched_snapshot = snapshot;
    mismatched_snapshot.execution.regions.clear();
    let reachable =
        std::collections::BTreeSet::from([al_core::DeclarationAddress::Function(entry.clone())]);
    let error = al_rust::lower_checked_region(al_rust::BackendRequest {
        project: &project,
        snapshot: &mismatched_snapshot,
        checked_region: region,
        typed_bridge_contracts: Vec::new(),
        selected_entry: entry,
        reachable_declarations: reachable,
        profile: BuildProfile::Debug,
    })
    .expect_err("reject a snapshot that no longer describes the project");
    assert_eq!(error.stage(), "backend-input");
}

#[test]
fn backend_request_rejects_region_not_bound_to_entry() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    let source = temporary.path().join("request.al");
    fs::write(
        &source,
        "agentlang 0.1;\nmodule request;\nfn run() -> U64 !pure { return 7u64; }\n",
    )
    .expect("write AgentLang source");
    let project = al_core::load_project(&source).expect("load checked project");
    let snapshot = al_core::project_snapshot(&project).expect("snapshot checked project");
    let entry = al_core::FunctionAddress {
        module_path: "request".into(),
        function: "run".into(),
    };
    let region_address = al_core::RegionAddress {
        function: entry.clone(),
    };
    let mut region = snapshot
        .execution
        .regions
        .get(&region_address)
        .expect("checked compute region")
        .clone();
    region.address.function.function = "other".into();
    let reachable =
        std::collections::BTreeSet::from([al_core::DeclarationAddress::Function(entry.clone())]);
    let error = al_rust::lower_checked_region(al_rust::BackendRequest {
        project: &project,
        snapshot: &snapshot,
        checked_region: region,
        typed_bridge_contracts: Vec::new(),
        selected_entry: entry,
        reachable_declarations: reachable,
        profile: BuildProfile::Debug,
    })
    .expect_err("reject region from a different entry");
    assert_eq!(error.stage(), "backend-input");
}

#[test]
fn backend_request_rejects_bridge_contract_absent_from_snapshot() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    let source = temporary.path().join("request.al");
    fs::write(
        &source,
        "agentlang 0.1;\nmodule request;\nfn run() -> U64 !pure { return 7u64; }\n",
    )
    .expect("write AgentLang source");
    let project = al_core::load_project(&source).expect("load checked project");
    let snapshot = al_core::project_snapshot(&project).expect("snapshot checked project");
    let entry = al_core::FunctionAddress {
        module_path: "request".into(),
        function: "run".into(),
    };
    let region_address = al_core::RegionAddress {
        function: entry.clone(),
    };
    let region = snapshot
        .execution
        .regions
        .get(&region_address)
        .expect("checked compute region")
        .clone();
    let reachable =
        std::collections::BTreeSet::from([al_core::DeclarationAddress::Function(entry.clone())]);
    let bridge = al_core::TransferPoint {
        source: al_core::NodeAddress {
            function: entry.clone(),
            node_id: "invented".into(),
        },
        from: region_address.clone(),
        to: region_address,
        value_type: "U64".into(),
        kind: al_core::TransferKind::ScalarResult,
    };
    let error = al_rust::lower_checked_region(al_rust::BackendRequest {
        project: &project,
        snapshot: &snapshot,
        checked_region: region,
        typed_bridge_contracts: vec![bridge],
        selected_entry: entry,
        reachable_declarations: reachable,
        profile: BuildProfile::Debug,
    })
    .expect_err("reject bridge contract not present in the checked graph");
    assert_eq!(error.stage(), "backend-input");
}

#[test]
fn backend_request_rejects_incomplete_reachable_declaration_closure() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    let source = temporary.path().join("request.al");
    fs::write(
        &source,
        "agentlang 0.1;\nmodule request;\nfn run() -> U64 !pure { return 7u64; }\n",
    )
    .expect("write AgentLang source");
    let project = al_core::load_project(&source).expect("load checked project");
    let snapshot = al_core::project_snapshot(&project).expect("snapshot checked project");
    let entry = al_core::FunctionAddress {
        module_path: "request".into(),
        function: "run".into(),
    };
    let region_address = al_core::RegionAddress {
        function: entry.clone(),
    };
    let region = snapshot
        .execution
        .regions
        .get(&region_address)
        .expect("checked compute region")
        .clone();
    let error = al_rust::lower_checked_region(al_rust::BackendRequest {
        project: &project,
        snapshot: &snapshot,
        checked_region: region,
        typed_bridge_contracts: Vec::new(),
        selected_entry: entry,
        reachable_declarations: std::collections::BTreeSet::new(),
        profile: BuildProfile::Debug,
    })
    .expect_err("reject incomplete reachable declaration closure");
    assert_eq!(error.stage(), "backend-input");
}

#[test]
fn compile_project_preserves_the_resolved_build_profile() {
    let temporary = tempfile::tempdir().expect("create temporary AgentLang project");
    let source = temporary.path().join("profile.al");
    fs::write(
        &source,
        r#"agentlang 0.1;
module profile;
fn entry() -> Unit !pure { return unit; }
"#,
    )
    .expect("write AgentLang source");

    for profile in [BuildProfile::Debug, BuildProfile::Release] {
        let generated = compile_project(&source, "profile::entry", profile)
            .expect("lower checked profile fixture");
        assert_eq!(generated.profile, profile);
    }
}
