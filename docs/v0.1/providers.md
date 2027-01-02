# External Operations and Provider Selection

> [0.2 extension: Per-region targets, provider selection and deployment policy](../v0.2/README.md). This document remains the 0.1 baseline.

**Draft 0.1 | Normative linking model, illustrative build records**

An external declaration is a promise to supply behavior. It is not a foreign import. The [core](language.md) defines what callers may observe. An implementation of the compiler, a code generation target and an implementation of a library operation are three independent choices. Rust is a candidate for the first two and for some providers. None is a language requirement.

## 1. What belongs where

| Artifact | Contains | Must not decide |
|---|---|---|
| Program graph and `.al` | Logical signatures, values, effects, control and predicates | Package, runtime, native symbol or machine architecture |
| Logical contract catalog | Exact operation revision, resource semantics, domain errors, observable behavior and conformance cases | Which candidate wins a build |
| Provider manifest | Operation revision, actual implementation, supported targets, adapters, requirements, evidence | Changes to the caller's contract |
| Deployment policy | Target features, grants, aliasing, allowed runtimes, trust requirements and selection priorities | Algorithm or implicit new effects |
| Build lock | Exact graph snapshot, catalog, toolchain, provider artifacts, bridges, policy and transitive dependencies | Floating versions or an unrecorded fallback |

An AgentLang module MUST NOT import a native namespace, depend on a native layout, branch on provider identity or invoke arbitrary host code. A binding that leaks a host exception, pointer, type name as a required discriminator or environment variable into the algorithm violates the interface. An opaque type names a domain concept, never an excuse to require a specific library. Backend independence of source does not guarantee that every target has a viable provider.

## 2. Behavioral obligations

Each `external` declaration includes two independent flags. `stable` promises equal returned values and domain errors for equal inputs under the same relevant resource state. `variable` permits variation described by the contract. `!pure` requires `stable`. `once` gives no permission to duplicate a call. `idempotent` promises that repeating the same logical request under the contract's stated conditions has the same externally relevant state effect as issuing it once. It does not promise equal response text, availability or safe retries after arbitrary intervening operations. A caller may never infer idempotence from a protocol verb.

The core inserts no implicit retries. A provider that needs a key for a retry must use a contract that supplies one. An operation with conditional or unknown idempotence is `once` unless the conditions are guaranteed for all valid requests. A timeout after a write may mean unknown outcome. Do not turn it into evidence of non-execution. A logical invocation can have private implementation steps only where the public behavior permits them.

For each operation `o`, let `Cₒ(x,w)` be the allowed set of observations for valid input `x` and abstract world `w`. The world includes resources named in the contract. A provider `p` and its conversions are admissible only if they accept every legal call and their observations refine the contract:

```text
Pₒ(x) implies Pₚ(encode(x))
decode(Obsₚ(encode(x), w)) ⊆ Cₒ(x,w)
Effectsₚ ⊆ Effectsₒ
```

The set includes failures, divergence and effect histories so that a provider cannot satisfy a total operation by never returning. The bridge must preserve values on the legal domain, including error tags. A provider may strengthen guarantees, never require a stronger precondition, silently narrow an integer, add telemetry or silently change resource meaning. Executable predicates cover only part of a contract. Missing evidence is unknown, not proof. Catalog authors must supply domain semantics where signatures alone are insufficient. A locked contract revision includes those semantics, not just the signature string.

## 3. How to wrap a library

First define the smallest useful domain interface. Specify the meaning of success, error variants, resource scope and behavior on boundary inputs. Then map that interface to a provider. For compatible scalar operations a declarative mapping may suffice. If it does not, the adapter owns conversion, host lifetimes, synchronization, cleanup, cancellation mapping where applicable and domain error translation. The graph contains none of those host details.

A provider description must identify the exact contract revision, provider revision, target constraints, implementation entry, runtime requirements, declared effects, input and output representations, bridge obligations, trust basis and available conformance evidence. Discovery tools may propose signatures from library metadata. They cannot deduce purity from the absence of `unsafe` or mutable parameters. Unknown effects disqualify a binding from a restricted signature. A trusted assertion must remain visible as an assertion. Static checks are not OS isolation.

A graph provider has a qualified `fn` entry and is checked with all of its transitive dependencies. A native provider has an adapter entry and an artifact identity. A backend intrinsic implements a core or catalog contract directly using target operations. A library can move from a native adapter to an AgentLang function without changing the caller. A direct assembler or machine-code backend can lower the same graph without a Rust stage. Device access, system calls and other irreducible boundaries still need a platform implementation.

### A complete replacement without a source edit

In [peak.al](examples/peak.al), `peak::maximum` folds a list using `&larger` and seed `0u64`. `larger` must return an input that is at least as large as either input. This uniquely specifies the maximum, including ties. Require total behavior and no effects. The graph provider `peak::local_larger` selects a field of a pair. It does not call `larger`.

| Build choice for `peak::larger` | What changes | What stays fixed |
|---|---|---|
| Adapter to a native unsigned maximum | Adapter artifact, bridge, code generation and evidence | Contract, caller and its callback edge |
| AgentLang `peak::local_larger` | Linked implementation closure and evidence | Same source files and operation path |
| Verified target intrinsic | Backend implementation and target evidence | Same observable unsigned maximum |

Conformance inputs include `[] → 0`, `[0,0] → 0`, `[9,3,9] → 9`, and `[0,18446744073709551615] → 18446744073709551615`. A signed comparison is not a compatible optimization. These are expected results, not measurements of a specific library.

### Implemented Rust catalog slice

The development backend currently approves two catalog entries: one pure target intrinsic and one generic host-callback transport. The latter selects the ABI bridge only; it does not pin or endorse the host's operation implementation.

| Provider ID | Catalog revision | Logical contract revision | Rust implementation |
|---|---|---|---|
| `agentlang.rust.u64-maximum@1` | `agentlang.rust-builtins/1` | `agentlang.math.unsigned-maximum/1` | `::std::cmp::max` |
| `agentlang.host.json-callback@2` | `agentlang.host-bridges/2` | `agentlang.host.callback-transport/2` | Generated synchronous callback wrapper |

The `agentlang.rust.u64-maximum@1` binding is accepted only for a pure, effect-free, stable, idempotent external with signature `(a: U64, b: U64) -> U64` and the three `larger` postconditions above; mismatched signatures or clauses fail at `provider-resolution`. The `agentlang.host.json-callback@2` transport is accepted only for non-pure externals with declared effects and `variable once` behavior, then lowering checks that the signature's wire types are supported. The generic transport does not verify that a host callback implementation satisfies its operation's logical contract. An application-supplied path or arbitrary Rust symbol is not a provider choice. A negative test adds `read(samples)` to the maximum external declaration and confirms that the pure catalog provider is rejected rather than inheriting an extra resource grant. The published `.al` remains unchanged when selecting either this provider or `peak::local_larger`:

```bash
al compile docs/v0.1/examples/peak.al peak::maximum \\
  --native-provider peak::larger=agentlang.rust.u64-maximum@1
```

Generated projects include `agentlang-native-providers.json` with the external declaration, provider ID, catalog revision and logical contract revision, plus `agentlang-build-lock.json` with the selected entry, debug/release profile, project revision, resolved graph/native providers and a SHA-256 semantic build key. The semantic key covers the generated Rust, Cargo manifest, C ABI header, selected entry/profile, project revision and provider selections. It excludes `.hum` notes and the path-bearing diagnostic source map. After a successful CLI build, the lock also records SHA-256 identities for the `al` executable, generated `Cargo.toml`, generated `Cargo.lock`, generated Rust and native selection metadata, plus absolute Cargo/rustc executable paths, their SHA-256 identities and full version output, and the normalized offline build command; tests verify those hashes against the emitted files. A missing generated `Cargo.lock` is resolved offline and the build uses `--locked`, rejecting a stale existing lock without rewriting it. The CLI invokes those recorded toolchain paths instead of trusting the runtime `PATH`. `al compile --locked` requires a prior successful build lock and, before writing generated output, checks the semantic build key, all recorded generated-input hashes, the Cargo lockfile, provider-selection artifact, compiler executable, pinned Cargo/rustc executable identities and Cargo target. It fails closed on a missing or mismatched lock. After a matching locked build, or an unlocked build updating an existing output directory, the previous successful lock remains unchanged until Cargo succeeds and provenance is ready. A post-Cargo policy-artifact publication failure is tested to preserve the prior lock byte-for-byte, and final lock replacement is an atomic same-directory rename. This protects the recorded selection and build inputs; it does not attest to a generic host callback's operation implementation or runtime state. Provider source/artifact completeness and stateful runtime lifecycle remain open, so this is still not a complete reproducibility lock. The generated host ABI v1 and its C header are documented below; ABI header bytes are included in post-build provenance hashes.

### Deployment grant manifest (initial exact-effect and provider-capability slice)

Effectful `al compile` requests and providers declaring extra deployment capabilities require an explicit `--deployment-policy PATH` manifest. Version 1 is strict JSON with only `schema`, `grants` and `provider_grants`; each effect grant has one supported `mode` (`read`, `write` or `observe`) and a fully qualified `resource` path, while each provider grant names an exact versioned provider ID and capability. The compiler derives required effect grants from the selected entry's complete reachable declaration closure and required provider grants from the selected native provider catalog entries. It qualifies local resources with their declaring module and fails before creating output when any exact requirement is missing. Unknown fields, unsupported schema/mode, malformed paths or provider IDs, and duplicate grants are rejected. Pure builds with providers requiring no capabilities need no policy. Extra grants may be recorded but do not add calls or effects to the `.al` graph.

Example for the published `alerts` graph using the generic callback transport:

```json
{
  "schema": 1,
  "grants": [
    { "mode": "read", "resource": "alerts::samples" },
    { "mode": "write", "resource": "alerts::summary" }
  ],
  "provider_grants": [
    { "provider_id": "agentlang.host.json-callback@2", "capability": "host-callback" }
  ]
}
```

A successful policy-bound build writes a canonical copy to `agentlang-deployment-policy.json`, records both grant sets and the canonical policy SHA-256 in `agentlang-build-lock.json`, and includes the artifact hash in build provenance. A matching `--locked` build requires the same canonical policy and artifact bytes; a changed policy is rejected without rewriting the last successful lock. This is compile-time selection evidence, not runtime authorization; runtime enforcement remains the host's responsibility. The `host-callback` capability is a versioned provider requirement distinct from `.al` resource effects; the current generic transport does not provide a production host implementation or prove that a callback obeys its declared effects. Resource aliases, complete provider/artifact and transitive dependency pinning, and runtime enforcement remain open.

### Generated host ABI v1

Each generated Rust project now includes `agentlang-abi-v1.h` and builds both an `rlib` and a `cdylib`. The exported C symbol is:

```c
int32_t agentlang_entrypoint_v1(
    const uint8_t *input_ptr, size_t input_len,
    uint8_t *output_ptr, size_t output_capacity, size_t *output_len);
```

Input is one UTF-8 JSON object with exactly one key, `args`, whose array length and elements match the selected entry signature. The response is a JSON encoding of the entry return value. `U64` and unbounded `Nat` use canonical decimal JSON strings (`0` is the only zero spelling); `Bool` uses a JSON boolean; `Unit` uses `null`; lists use arrays; `Result<T,E>` uses a one-key `Ok` or `Err` object; enums use `{"tag":"Variant"}`; and records use objects with exactly their declared field names. Unknown keys, missing fields, invalid tags, wrong shapes and non-canonical numbers are rejected.

Status `0` means success, `1` invalid input or pointer arguments, `2` insufficient output capacity, and `3` an unwind-caught panic or response-encoding failure; a build configured with panic-abort cannot return a panic status. On status `2`, `*output_len` contains the required byte count and the output buffer is left untouched. Other failures leave `*output_len` at zero. The caller owns both buffers; the library does not retain them. The input and output byte ranges must be valid, writable/readable as declared, and non-overlapping with `output_len`; input and output ranges must also be disjoint. The ABI is synchronous and has no separate initialization/shutdown call for this pure generated slice. Stateful provider runtime lifecycle is not implemented.

The C header declares the symbol and status constants. The generated Rust tests exercise the ABI in debug and release; an additional C11 client was compiled, linked and executed against the generated shared library. Both ABI headers are included in build provenance, but this does not establish bit-for-bit shared-library reproducibility.

### Generated host callback ABI v2

Each generated project also includes `agentlang-abi-v2.h`. `agentlang_entrypoint_v2` receives a versioned callback table for one synchronous call. `invoke` receives the fully qualified external operation name and canonical JSON request bytes, and returns a host-owned response buffer; `release` is called exactly once after each successful callback that returns a non-null buffer. The callback table, user data and response buffer are not retained, and the callback must not unwind across the C boundary. Generated wrappers do not retry. Callback status `1` means unavailable/not executed and maps to ABI status `4`; status `2` means outcome unknown and maps to status `5`. Any other nonzero callback status also maps to status `5`, because an invalid status cannot establish that a write did not occur. A successful but malformed or ill-typed JSON response maps to status `6`. Domain errors such as `Rejected` and `UnknownOutcome` are ordinary encoded `Result` values and remain distinct from transport uncertainty. ABI v1 remains available for pure builds; invoking an effectful host-callback provider through v1 returns status `4` because v1 supplies no host context.

The table is scoped to the current entry call and stored on a thread-local stack so synchronous nested entry calls restore the prior host context. An undersized callback table is rejected with ABI status `4` before dispatch. This implements invocation-time callback wiring, not runtime initialization/shutdown, async cancellation or host-adapter provenance. The generic bridge provider ID records the transport choice but does not lock the host's operation implementation. Generated debug/release tests use scripted recording callbacks for both `alerts::run` and `order::snapshot`. They verify ordered read/write calls, unavailable-read suppression, exact natural count, old journal text after one completed mark, rejected and uncertain write outcomes, no implicit retry, one release per successful host buffer and distinct transport-status mapping. A C11 host client also includes the generated ABI v2 header, links against the generated `cdylib`, and executes the `order::snapshot` path in debug and release, checking the ordered callback bytes and response-release count. These checks exercise generated transport behavior, not production host adapters or their state lifecycle. The native catalog declares the `host-callback` deployment capability, and the CLI verifies that exact provider grant before building; it does not make the callback implementation enforce that grant. Host operation source/artifact provenance remains open. The host ABI header is included in build-key and provenance inputs.

## 4. Mixed ecosystems in one build

The [alerts module](examples/alerts.al) uses two logical operations. `alerts::load` reads one finite snapshot of unsigned observations in source order, preserving duplicates. It returns `Err(Unavailable)` when no snapshot can be obtained. `alerts::save` requests one replacement of the summary with the exact nonnegative count. `Ok(unit)` confirms replacement; `Err(Rejected)` confirms no replacement; `Err(UnknownOutcome)` means the state cannot be inferred. These are the allowed variants per operation even though the example shares one enum. Neither operation authorizes other writes or automatic retries.

The following tables describe hypothetical candidate mappings, not installed software or a lockfile syntax.

| Logical operation | Candidate A | Candidate B |
|---|---|---|
| `alerts::load` | Rust adapter to a snapshot reader | C++ adapter to a snapshot reader |
| `alerts::save` | Go service adapter accepting a decimal natural | Rust adapter to the same logical summary store |

A deployment can select the Rust reader and Go writer together. The bridge for the reader must preserve every `U64`, list order and `Fault` tag. A runtime that transports all numbers as binary64 cannot transport the full `U64` domain as numbers. The writer may receive `Nat` as a canonical decimal string without leading zeroes except `0`. A provider limited to a fixed-width count cannot accept every `Nat` without a contract restriction. Wire choices are build concerns, not AgentLang types.

For each boundary the resolver must establish an explicit bridge: a shared value representation, a checked conversion, a compatible native call or a permitted service boundary. A remote bridge is eligible only if the logical resource and deployment grant cover that access and its failures. A transport must not add a new observable failure or external data destination. For opaque values, require compatible representations, a certified conversion, or common placement. If no compatible set exists, reject the build rather than inserting a lossy conversion or exposing a host handle.

## 5. Resolution and reproducibility

1. Freeze the graph snapshot, entry, catalog revisions, target, grants, alias assumptions and policy. Enumerate the transitive logical closure, including callbacks and every branch.
2. Filter candidates by contract, coverage, target, allowed effects, evidence and policy. For a proposed graph provider expand its own obligations. Reject linked recursion. Retain rejection reasons.
3. Solve for a compatible **set** of candidates and bridges. Local winners may be incompatible with one another. Recheck resource aliases, runtime compatibility and transfer restrictions on the complete set.
4. An agent may rank feasible sets by declared objectives such as latency, deployment size or avoiding an extra runtime. Report measurement provenance. Missing cost data is not zero. Do not trade correctness or permission for a better score. If policy does not authorize a choice, present the alternatives for review.
5. Record the selected set with exact immutable identities and evidence. A locked build reuses it or fails. A changed selection requires a new build record and revalidation, not an automatic substitution during execution.

A failure should identify the operation, required contract, candidates eliminated, incompatible edge or policy, and a remedy that does not silently change the program. A new build may need review even with an empty graph diff. Identical pins establish a reproducible selection; bit-for-bit artifacts require additional toolchain guarantees.
