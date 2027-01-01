# AgentLang Implementation Plan

**Status:** Task 1 and the tested 0.1 subset of Task 2 are implemented. The loader retains source spans, resolves all declarations before bodies, and the executable parser is checked against the published Lark grammar on four v0.1 examples, nested arithmetic and constructor expressions, the two-module split fixture, one v0.2 domain example, and four negative mutations; v0.1 also rejects v0.2 domain syntax. `ProjectSnapshot` indexes symbols, typed ports, graph edges, callback slots, return selectors, contract references, reverse dependencies, execution regions, source IDs and inferred plan types; parse/print/parse tests compare normalized graph structure and semantic revisions. Module semantic revisions ignore source-line movement and expression-only whitespace/parentheses while detecting changes to literals, contracts and external behavior. Project note revisions additionally hash the transitive closure of referenced modules conservatively, so a change in any reachable module makes dependent notes stale. The tested checker rejects unresolved references, incompatible calls and callbacks, invalid `Result` use, undeclared effects, unordered conflicts, cycles and recursive types. Effect checks traverse nested calls in node and return expressions, and nested node effects participate in unordered-conflict detection. Expected types also flow into direct-call arguments, validating nested `Result` injections and record/enum constructors. Structured diagnostics cover unresolved references, contract errors, node type errors, return type mismatches, recursive call/type cycles, undeclared effects and unordered effect conflicts. Incremental candidate revalidation parses the full candidate, compares per-module semantic revisions, and rechecks detailed function-body semantics for changed declarations and their reverse dependency closure in both base and candidate snapshots. Parity tests compare acceptance, the complete structured diagnostic returned by the current single-diagnostic checker, and rendered errors with full clean checks for transitive callback users, domain boundaries, effects, changed contracts and a valid callback change. The accepted v0.2 grammar parses and retains compute/relational placement; relational inference, compute-placement rejection, explicit `rel::collect` transfer-point generation and unmaterialized-plan rejection are tested. Relational callers permit only an unannotated, pure single Bool field-path projection as a cross-domain specialization; other compute-body calls and non-relational external calls or callback targets fail with AL4003 rather than silently falling back; compute callers reject unbridged scalar results and require `rel::collect` for relational lists with AL4002. Shared-helper specialization and general cross-domain value typing remain open. Full expression semantics beyond the tested subset also remain open.

**Goal:** Make a multi-module program easy for an agent to change and for a person to inspect. Compile one checked graph through multiple backends. Evaluate these claims with independent proof-of-concept exercises, including an example implementation of an HTTP server with a guestbook.

## Application and infrastructure boundary

| Responsibility | Rule |
|---|---|
| Application | All application logic, private modules, validation, routing, application tests and persistence policy belong in `.al`. No handwritten native glue or general-purpose foreign evaluator. |
| Data access | Schemas, queries, mutations and transactions are typed relational subgraphs in ordinary `.al` modules. No ORM, embedded SQL, handwritten `.sql` query resources or application logic hidden in stored routines. SQL is generated output. |
| Infrastructure | Nix, Docker, CI, build scripts and deployment commands may coexist in the repository. They may package, provision and deploy, including applying reviewed schema changes. They cannot implement application behavior or inject foreign logic. |
| Specialized resources | Declared resources such as static HTML, CSS and regular expressions may be integrated through validated interfaces. No business decisions in executable templates. `.hum` is display-only. |
| Toolchain and ecosystem | Reusable libraries, drivers, the HTTP host and compilers may use other languages. Accept only reviewed bindings. Generated target code is disposable, never hand-maintained source. |

**Architecture:** Resolve all modules into one typed graph. Determine an Execution Domain for each region, then select a compatible backend, providers and typed bridges. The first pair is `compute` through Rust and `relational` through parameterized SQL for SQLite or PostgreSQL. A single pure definition may have both specializations if their semantics agree. No implicit fetch or host fallback. Distinguish domain, compiler target and library implementation.

**Specification:** Use `docs/v0.1/{README,language,text,providers,workflow}.md`, its grammar and four examples as the baseline. The v0.2 domain and relational rules documented in `docs/v0.2/{README,relational,text}.md` and `docs/v0.2/agentlang.lark` are accepted; implementation and executable support may still be partial, and must be reported as such.

## Starting point and scope

| Existing artifact | Keep | Work still required |
|---|---|---|
| `text.md` and `agentlang.lark` | One file per module, `module` declaration, absolute paths, qualified callbacks | Project discovery, cross-file resolution, diagnostics and incremental invalidation |
| `language.md` | Typed nodes, explicit effects, contracts, iteration, ordering and return barriers | Executable checks, semantic queries and lowering |
| Four `.al` examples | Compatibility fixtures for parsing, selection, iteration, errors and ordering | Multi-file cases, actual executions and reproducible comparisons |
| `graphs/index.html` and SVG illustrations | Visual vocabulary, source inspection and worked examples | A viewer driven by arbitrary project graphs, not hand-positioned examples |
| `providers.md` | Logical interfaces independent of native implementation | First binding format, checked adapters and reproducible selection |
| `workflow.md` | Human decisions and atomic edits | Change previews, note freshness, actual checks and navigation history |

The first implementation targets an explicit subset of the 0.1 core plus project tooling and the 0.2 domain extensions. Unsupported operations must produce explicit diagnostics. Do not advertise the full language, a working multi-runtime resolver or a verified compiler on the strength of the guestbook.

## Delivery order

| Milestone | Depends on | Reviewable result | Relative effort |
|---|---|---|---|
| A. Project graph | Baseline | Split an existing example into modules, resolve it, inspect callers and validate an edit | L |
| B. Human explanations | A: stable addresses | Optional `.hum` next to each `.al`, with stale-note detection | S–M |
| C. Interactive viewer | A + B | Open a `.hum`-first overview, switch display modes and return to the exact call site | M–L |
| D. Rust backend | A: checked graph | Run existing examples, including real provider substitution, through generated Rust | L |
| E. Relational model and SQL backend | A + C + D | Compile the same typed subgraph for SQLite and PostgreSQL; verify on both engines | L |
| F. Proof of concept: integration | C + D + E | Example implementation of an HTTP server with a guestbook, built from one graph for both targets | L |
| G. Proof of concept: evaluation | F | Assess agent changes, human navigation and cross-language provider reuse separately | M |

Effort is a planning judgment, not a time estimate. Start with a small end-to-end path: move one predicate to a second module, attach one explanation, open it from the caller and return. Do not finish a general editor or all language features before this works. Compiler work need not wait for viewer polish. Reuse the guestbook data model as a fixture before HTTP is available.

## Global constraints and review focus

- The semantic snapshot consists of resolved `.al` declarations, not directory names, UI labels or host packages. The build identity additionally includes region boundaries, target per region, dialect capabilities, conversion rules, schema revision, policy, providers and toolchain. Presentation has its own revision.
- A code change cannot silently weaken a contract, add a permission, change a provider or revise the acceptance criteria. Inspect and approve these as distinct changes.
- A `.hum` note is plain, non-authoritative display data. It never executes, grants access, controls compilation or counts as an instruction to an agent. Present computed types, contracts and effects independently of commentary.
- Check these failure modes explicitly: resolving the wrong module after a move (A), matching a stale explanation to a reused ID (B), losing the caller when two sites share a callee (C), executing an untaken effect or dropping an unused write (D), silently changing query meaning across dialects (E), and reporting success when persistence failed (F).
- For each implementation task, first add the named failing case, confirm the intended failure, implement the smallest change, rerun that case and the affected suites, inspect the diff and commit the verified unit. Preserve all reference fixtures. No ignored tests. Work directly, without delegation.

## Proposed repository map

| Path | Responsibility |
|---|---|
| `flake.nix`, `flake.lock`, `Cargo.toml`, `Cargo.lock` | Reproducible dev shell, CLI, checks and demo applications |
| `docs/project/{modules,human-notes,build-profiles}.md` | Project, annotation and linking conventions, separate from core syntax |
| `crates/al-core/src/{syntax,project,resolve,ir,check,query,edit}.rs` | Parser, module set, resolved graph, validation and semantic operations |
| `crates/al-hum/src/lib.rs` | Deserialize, validate and attach human notes to a view snapshot |
| `crates/al-cli/src/main.rs` | One command surface for people and automation, with structured diagnostics |
| `crates/al-view/src/{export,projection}.rs`, `viewer/{index.html,graph.js,style.css}` | Graph projection and portable local viewer |
| `crates/al-rust/src/{lower,emit,sourcemap,link}.rs` | Checked graph to generated Rust, source locations and provider closure |
| `crates/al-runtime/src/{values,contracts}.rs` | Faithful value representation and runtime checks |
| `crates/al-core/src/domains.rs` | Domain checking, placement, cross-domain dependencies and bridges |
| `crates/al-rel/src/{schema,plan,types,import}.rs` | Logical schemas, typed relational plans and read-only catalog import |
| `crates/al-sql/src/{lower,sqlite,postgres,bind,sourcemap}.rs` | SQL generation, dialect checks, typed parameter and result mapping |
| `providers/{http-host,sqlite,postgres,text-html}/src/lib.rs` | Reusable host, drivers and serializers, no application-specific policy |
| `examples/{split-alerts,guestbook}/`, `tests/e2e/` | Multi-module fixtures, complete demo and end-to-end acceptance |

## A. Build the project graph first

### Task 1: Define project membership and addresses

- [ ] Classify inputs by responsibility, not extension alone. In `crates/al-core/tests/application_boundary.rs`, accept a project with an infrastructure flake, deploy script and stylesheet. Reject an application-local native handler, executable code disguised as metadata, a driver API accepting raw application SQL and an application function injected by a build hook. Check declared inputs and actual binding provenance. Record what still requires review.

- [ ] Specify `AgentLang.toml` with source roots, an optional application entry and language profile. Resolve roots relative to the manifest, not the process working directory. For a single example file support a single-module mode. Library projects have no required entry.
- [ ] Keep the existing rule: one `.al` file declares exactly one module, and its `module` path is its identity. A directory layout matching module paths is a convention, not a second naming system. Moving a file with its sidecar must not change references. Reject duplicate canonical files, duplicate module paths, path escapes and missing roots. Ignore generated artifacts outside source roots.
- [ ] Use existing qualified paths for calls, types, constructors, resource names and callbacks. A bare name is local. Do not add `include`, wildcard imports or host package lookup. Aliases can follow later if actual projects justify them.

Proposed project manifest for the proof-of-concept example, not AgentLang syntax. Retain the 0.1 profile for existing fixtures:

```toml
[project]
language = "0.2"
sources = ["src"]
entry = "guestbook::app::handle"
```

Example of the first compatibility fixture: move `high` into a file declaring `module filters;`. In the existing `count_high` body the only callback change is `@kept: List<U64> = core::filter(xs, &filters::high);`. Keep the original example unchanged. This should require no grammar extension.

**Gate:** `crates/al-core/tests/modules.rs` covers distinct modules with identically named functions, a moved file, a missing target, a qualified callback, a qualified record and a duplicate declaration. Run `nix develop -c cargo test -p al-core --test modules` after introducing the workspace.

### Task 2: Resolve and check before generating or drawing

- [x] Parse all sources into declarations with file and span information. Collect names and signatures first, then resolve bodies, including forward references. Never concatenate files. Compare syntax acceptance with the published Lark grammar on all baseline examples and negative mutations.
- [x] Produce `ProjectSnapshot` with module and symbol indexes, typed ports, explicit completion edges, callback slots, return selectors, contract references and reverse dependencies. Use separate addresses for types, declarations and ports; keep call-site identity distinct from callee identity. Staging an edit against a base snapshot belongs to Task 3.
- [x] Assign ordinary operations to `compute` by default and track domain constraints, call-site specialization, plan types, source IDs and transitive effects. Test parse/print/parse graph equality.
- [ ] Finish execution-domain placement and boundaries. The accepted v0.2 `domain compute` / `domain relational` syntax is parsed and retained in `ProjectSnapshot`; unannotated `rel::` operations, including nested return expressions, infer a relational region, while explicit compute placement is rejected. 0.1 source/manifest compatibility is enforced. Relational callers permit a narrow shared-helper specialization for unannotated, pure, one-parameter functions returning Bool whose return is a Bool parameter/field projection or a recursive composition of such projections and Bool literals using `core::not`/`and`/`or`/`implies`; other compute-body calls and non-relational external calls or callback targets fail with AL4003 rather than silently falling back. Compute callers reject unmarked scalar results from relational regions and require `rel::collect` for relational lists, both with AL4002; a `transfer scalar` call-site declaration is accepted only for a direct compute-to-relational call returning `Result<U64, E>` without callbacks, and the checker records it as a distinct scalar transfer point. Core list operations such as `filter` and `map` reject a relational plan before materialization; an explicitly materialized list may be forwarded through relational helpers, and its transfer point remains anchored to the indexed `rel::collect` node through cross-module helper chains and nested `core::ok` returns. v0.1 rejects the new clause. This remains partial: exact-one provenance and lossless argument/result/error mappings are not proven, and no relational backend or runtime bridge exists. General cross-domain value typing and specialization remain open.
- [x] Check the implemented subset for type equality, callback signatures, error consumption, effects, resource conflicts and cycles. Nested callees and callbacks in node and return expressions are checked for declared effects; nested callback call sites in return expressions retain distinct identities and are included in project snapshot callback slots, reverse dependencies, `callers` and `impact`; nested node effects also participate in unordered resource-conflict checks. Distinguish module-reference cycles from recursive calls and recursive record types; preserve cycle paths across files and allow harmless reciprocal module type references.
- [ ] Extend expression checking beyond the tested subset, including general operators and expressions not represented by the supported recursively nested core calls. Nested core calls now validate through multiple levels; recursive nested `core::map` and `core::filter` calls accept and check direct callback arguments, infer their resulting list types, and reject incompatible callback input types; nested direct helper calls inside core operators, including cross-module calls, are type-checked, including their arguments and result types; `core::case_result` infers a nested `core::ok` or `core::err` input from its branch callback payloads; `core::choose` propagates a nested input type only when both branch callbacks agree; and `core::iterate_while` infers a nested state only when predicate and step accept the same state type; `core::fold` derives a nested seed type from its step accumulator and return contract. Nested `core::ok` and `core::err` propagate the enclosing expected payload type recursively, including inside annotated nodes and direct-call arguments, while retaining diagnostics on the inner failing node. Record and enum constructors are checked in return expressions and direct-call arguments against their enclosing expected type, including nested constructor payloads; direct-call return types compare canonical nominal identities, accepting the same enum through a helper while rejecting a different enum with the inner constructor diagnostic. Direct return expressions for `core::map`, `core::filter`, `core::choose`, `core::case_result`, `core::fold` and `core::iterate_while` now infer their result type from callbacks or accumulator/state contracts and validate those signatures before comparing against the enclosing return type.
- [x] Emit structured diagnostics with stable reason codes, source locations and full symbol paths for unresolved references, contract/type/return errors, recursive calls/types, value/completion dependency cycles and effect errors. Include node IDs where applicable and a related location for call/type/node cycles and effect failures. Invalidate changed definitions and their reverse closure, including callback users.
Incremental invalidation closure is tested, but an incremental checker and proof against a full clean check are deferred to Task 3 by decision; the current tests do not establish incremental revalidation equivalence.

**Gate:** `crates/al-core/tests/{resolution,validation,incremental}.rs`. Check all four baseline examples and `examples/split-alerts/` without installing providers. Rename a referenced function without its caller, introduce a call cycle, remove `after` from the journal example and omit a transitive write effect. Each must fail for the right reason.

### Task 3: Give agents a bounded change workflow

- [x] Expose `al check`, `al describe`, `al callers`, `al impact` and `al patch --dry-run` with versioned JSON output. Return the necessary neighborhood, source locations, affected execution domains, generated dependents and contract summaries without forcing the agent to load the whole project. Schema 1 dry-run output includes implementation references, separate contract/effect/note summaries, affected module revisions and candidate revision; candidate validation uses a temporary project copy and does not modify source files. Malformed `.hum` is reported separately as a note error and does not make a valid graph candidate invalid.
- [x] Stage a multi-file change against its base snapshot. Check the candidate graph before publication. Report implementation, contract, effect and note changes separately. Require explicit permission for protected changes. For an accepted patch, use a staged snapshot with a recoverable publication record; test interruption instead of assuming multiple file renames are atomic. `al patch --stage` now persists the validated candidate plus base/candidate revisions, before/after source text, and protected-change categories derived from semantic contract references, declared purity/effects, transitive effects, execution-region constraints, call-site and target domains, transfer points, and note diagnostics; JSON reports these categories, and `--publish` requires `--allow-protected` when the list is nonempty. A stale-note stage is tested to refuse publication without the flag and accept it with the flag. `--publish STAGE_ID` rechecks the candidate, snapshot and per-file before-images before atomically replacing each changed file; `--recover` resumes an interrupted publication from the journal. A simulated interruption after one file recovers all files to the staged revision, and tests confirm an unaffected module is byte-for-byte preserved. Candidate validation recreates empty declared source roots from the manifest. Staging supports both qualified-reference rewrites and schema-1 JSON source edits (`--edits`): each edit names a declared existing `.al` path and an exact old/new fragment; the old fragment must be nonempty and unique. Multi-file candidates are parsed and incrementally revalidated in a temporary project copy, and dry-run/stage never write source files. Adding or removing modules/files is not supported. Protected changes remain blocked at publication unless `--allow-protected` is explicit. Incremental revalidation is implemented and parity-tested separately below.
- [x] Implement incremental revalidation for a staged candidate and compare acceptance plus the full structured diagnostic currently returned by the checker with a full clean check of the same candidate. The candidate is fully parsed; per-module semantic revisions identify changed modules; all declarations in those modules and their reverse dependency closure in both base and candidate snapshots receive detailed function-body checks. Project-wide structural, type-cycle, reference-resolution and contract checks still run. Parity tests cover direct/transitive callers through callback users, domain boundaries, transitive effects, changed contracts and an accepted callback change. The checker still reports one diagnostic per run, not an accumulated diagnostic list.

**Gate:** `crates/al-cli/tests/edits.rs` and `crates/al-core/tests/incremental.rs`. Change a local predicate to a qualified callback across two files. A valid patch must preserve unaffected modules. Reject stale snapshots and broken callers without partial publication. The incremental suite compares structured diagnostics and acceptance with a full clean check for callback users and their transitive callers, domain boundaries, effects, changed contracts and a valid candidate. A simulated interruption must recover one consistent revision.

## B. Keep natural-language explanations outside the algorithm

### Task 4: Specify and validate a sidecar

- [ ] Pair `src/rules.al` with `src/rules.hum` by exact basename in the same directory. Allow zero or one sidecar. Prefer UTF-8 TOML inside `.hum` initially: readable multiline text, existing parsers, no new executable grammar. Keep ordinary lexical comments accepted for 0.1 compatibility; generated human explanations go only into `.hum`.
- [ ] Use module, function and node anchors, optionally a named input or an outgoing branch. The declared module must match its neighbor. Resolve anchors against the graph, never a line number, translated caption or nearest similar name. Keep locale and editorial ownership on each note. Try the requested locale, then the project default. If no current note is available, show a plain-language warning and a factual, visibly auto-generated label derived from the graph. Never substitute a technical name or type in explanations-only mode.

Proposed `rules.hum` fragment for review:

```toml
version = 1
module = "guestbook::rules"

[[note]]
target = "validate/@nonempty"
locale = "ru"
author = "agent"
title = "Проверить текст сообщения"
why = "После удаления пробелов сообщение может оказаться пустым. Такую запись не сохраняем."
```

- [x] Record a semantic revision of each note against its target and the transitive closure of referenced modules. New notes without a revision are unverified. Warn on stale, orphaned and duplicate anchors; reject mismatched modules and malformed sidecars without silently reattaching notes.
- [ ] Preserve human edits and show regenerated text as a separate diff. Existing `.hum` files are never rewritten by validation. `al notes diff CURRENT.hum PROPOSED.hum` provides a read-only line diff for a caller-supplied proposal, but it does not generate prose, validate anchors or merge changes; automatic regeneration and its review flow remain open. Plain-text note policy, escaping, control-character validation and explicit `[[rename]]` mappings are implemented; a mapping is exact, applies in memory and never rewrites the sidecar. Duplicate sources, empty/no-op mappings fail, unresolved destinations remain orphan warnings, and mapped notes still require a current revision.
- [ ] Put module and major block titles and short purposes from `.hum` directly on the first screen. Provide rationale on selection. Compute guard, type, contract and effect facts separately from the notes. Escape all content, render it as text, and do not load remote content. Human prose must not be required by semantic tools.

**Gate:** `crates/al-hum/tests/sidecars.rs`. Edit only `.hum`, change locale, delete it and break its syntax. The viewer must change or warn; `al check`, the semantic snapshot and the backend input must stay identical. A separate `al notes check --strict` can fail documentation CI. Reuse a node ID for a different comparison and require a stale warning. Verify a human note survives regeneration.

## C. Build the first human-facing tool

### Task 5: Generate two projections with two independent display modes

- [ ] Generate a view model from `ProjectSnapshot` plus validated notes. Accept any checked project, not a fixed list of examples. Keep `al view --export` as a portable, read-only HTML export; the default local viewer may write only the separate presentation sidecar, never project logic.
- [ ] Open the project overview in **Explanations only**. Use `.hum` titles and short descriptions as the primary content of collapsed blocks. Show decisions, effects and possible failures in words. Hide raw symbols, source, signatures and backend labels throughout this mode, including the inspector, tooltips and accessible outline.
- [ ] Offer **Explanations + code and details** as the only other mode. Keep the same descriptions alongside symbols, port types, effects, conditions, contracts and exact `.al` source. Include domain boundaries, materialization, transaction outcomes and target diagnostics. Link read-only generated statements when available; hide secrets.
- [ ] Let people independently select control flow or dataflow at every depth. Show branch choice, return barriers and explicit ordering in the first projection; ports, fan-out and parameter binding in the second. Distinguish data, invocation and completion edges, illustrative values and recorded traces. Preserve graph identity and selected location across mode changes. Opening a module, function or callback must not reveal code automatically.

**Gate:** `crates/al-view/tests/projections.rs`. Compare exported node and typed port identities with the resolved graph for all four examples and the split fixture. Check that an untaken callback is not an unconditional call and that `mark` is visible even though its value is not returned. Current tests compare nodes, typed ports and every snapshot edge (kind and endpoints) against the resolved graph for all five fixtures; show module/function `.hum` titles and purposes in collapsed summaries; render callback slots separately; place typed ports, edge details, execution domains, and materialized-row/scalar transfer points in the dataflow projection; render exact escaped declaration source only as technical detail; show a return barrier after the last flow node; verify `order::snapshot` displays the ordered `mark` node while returning only `@before`; and distinguish current, stale and unverified `.hum` revisions using the same transitive project revision rule as note validation. Remaining projection and interaction checks are still open.

### Task 6: Drill down and return without losing context

- [x] Selection opens an inspector in the active display mode. Provide rationale in both modes and technical facts only in the second. Double-click or Enter drills into the selected block. A native external operation ends at its declared contract without an invented body.
- [ ] Resolve and select a provider for native external operations. The current snapshot has no provider binding; the viewer states that absence instead of inventing a provider.
- [x] Keep route history for the static project snapshot, call site, projection, selected location, zoom, pan and expanded groups. Keep display mode independent from route history. Provide breadcrumbs, Up, Back and Forward; Up goes to the containing scope, and Back restores cross-module routes, viewport, selection and stale locations.
- [x] Support keyboard-only operation, a searchable accessible text outline, and deterministic initial layout with stable positions for untouched nodes. The technical graph remains usable with all `.hum` files removed.
- [x] Start at a project-wide call map with resolved function-call edges. Drill from a function into its control-flow and dataflow graphs, then follow call and callback links to any deeper function while retaining the exact caller in route history. Overview node positions are independently stored in the presentation sidecar.
- [x] When a `.hum` note is absent, replace generic unavailable text with a neutral, graph-derived auto-description. Keep raw symbols and types out of explanations-only prose; disclose that a label is generated.
- [x] Render the control-flow projection as a readable top-down flowchart with visible directed connectors; distinguish data dependencies from completion/return-barrier edges and recompute connector geometry after node movement, projection changes and zoom. Let the viewer move every control-flow and dataflow node by pointer or keyboard, save independent projection coordinates automatically in a separate versioned presentation-sidecar when `al view [PATH]` is used. Preserve `al view --export PATH OUTPUT --layout FILE` for explicit static exports and imports. Keep obsolete addresses instead of deleting placements, and reject coordinates outside the supported canvas.
- [x] On Linux, host the existing loopback-backed viewer in an embedded WebView when a graphical session is available. Keep the same graph UI, sidecar autosave and portable HTML export; use the loopback server without a window in headless sessions.

**Gate:** `tests/e2e/viewer.py`, run by `checks.viewer-e2e` in the Nix flake. Assert that the first screen shows actual `.hum` titles and descriptions without a click. Test both modes in both projections. Verify that selecting or opening a block never leaks code in the default mode, that explanations remain beside the correct source in the second mode, and that switching modes preserves selection, expanded groups and viewport. Navigate `run → publish → count_high → filters::high`, switch projections and return to the exact filter port. Repeat from another caller of the same function. Test a missing note, stale note, narrow viewport and keyboard navigation. Open a new module added after viewer development without changing the viewer. Manually confirm the user can explain the failed-read path without opening generated Rust. The E2E verifies that `alerts::load` ends at its declared external contract without an invented body; provider selection remains unverified because the current snapshot has no provider binding; details mode now states that absence explicitly rather than inventing a provider. A separate 3-module export with every `.hum` sidecar absent still opens the graph and exposes source only in details mode. Keyboard E2E drills from `alerts::run` to `alerts::load` and uses Up to return to the containing module. Back and Forward preserve the active display mode independently of route navigation. The static export emits stable callback, declared-call, and per-projection call-site anchors; accessible Up/Back/Forward controls navigate the route, breadcrumbs expose the current route as human-readable, keyboard-operable history targets, and browser E2E verifies function, node, and module selections keep their human explanations in prose mode and reveal technical facts only in details mode, and keyboard-activates a breadcrumb back to a cross-module caller followed by Up navigation to the containing function while checking focus and route anchors; browser history serializes route anchors, projections and per-route views into each entry and restores the anchor, saved projection, scroll position, expanded disclosure chain, inspector selection and keyboard focus. Before pushing a route, the prior browser entry is updated with the full route stack so Back/Forward controls remain coherent after a reload. Missing route targets remain visible as a stale-location inspector state instead of leaving a misleading previous selection. Keyboard-operable node buttons and native disclosure summaries feed a mode-aware inspector: rationale is always shown, while technical node and declaration facts are hidden in explanations-only mode. Call nodes with a declared target drill via Enter or double-click while retaining the caller node in route history. Typed ports expose keyboard-selectable anchors and restore their selection in the inspector from route history. Direct hash loads infer DFG for typed ports and restore persisted route state when the browser history entry matches the anchor. Popstate entries whose saved route index is outside the current in-memory route stack reset to their saved anchor rather than indexing a missing route. Search restores disclosure state when cleared and matches typed port identities as well as nodes and scope titles. Unit tests check the generated inspector/navigation structure and JavaScript syntax. A headless Firefox E2E verifies explanations-only hides typed-port details and a new module's missing-note source, details mode reveals exact facts, the selected-port 2×2 mode/projection matrix, typed-port search restores disclosure state, the `run → publish → count_high → filters::high` route and a cross-module alternate caller to `count_high` preserve exact anchors, direct typed-port hashes, keyboard activation of callback links and call drill-down, keyboard breadcrumb and Up navigation with focus restoration, caller viewport restoration, route-state reload, keyboard Back/Forward, stale-route reporting, and a 390px no-horizontal-overflow layout; manual visual acceptance remains unverified because the desktop interaction bridge is unavailable.
**Verified Task 6 behavior:** The headless Firefox E2E opens on a project-wide call map with directed function edges, drills into functions and follows calls/callbacks to deeper graphs, and confirms that generated fallback prose derives each function's action summary from its graph steps, stays free of raw symbols and types, and never shows “Description unavailable”. It also exercises accessible outline navigation, visible directed SVG connectors whose geometry changes after node movement, pointer and keyboard movement of overview/flow/data nodes, static sidecar download/reload, and the simpler local-viewer flow: one `al view [PATH]` command starts a loopback browser UI, automatically saves moved-node positions to `agentlang-presentation.json` beside the project, and restores them after a page refresh. The CLI integration test verifies the HTTP page, sidecar write and reload after server restart. Provider binding and manual visual confirmation remain open.

**Linux WebView runtime confirmation pending:** The Linux `al-cli` build now links Wry/Tao against GTK and WebKitGTK, and the existing CLI test still exercises the headless loopback server and sidecar persistence. The embedded window path has not been manually launched in this SSH environment because it has no graphical session; confirm window creation and close behavior on a Linux desktop before treating the GUI path as runtime-verified.

## D. Compile compute regions through the Rust backend

### Task 7: Lower the pure subset and run it

- [ ] Define a backend boundary taking a checked region, its typed bridge contracts, selected entry, reachable declarations and a resolved build profile. Lower compute nodes only. Reserve relational plans for the SQL backend, preserving source IDs on both sides. Start with `euclid::gcd`, then `peak::maximum` with its AgentLang provider. Generate a separate Cargo project under `target/agentlang/`; never require manual edits to generated Rust.
- [ ] Preserve exact `U64` behavior, unbounded `Nat`, record layout at the logical level, enum and result tags, strict Boolean operations, checked arithmetic, preconditions, postconditions, `fold`, `filter`, `map`, `len`, `choose`, `case_result` and `iterate_while`. Use explicit checks in release builds. Reject unsupported constructs with a located diagnostic rather than silently changing semantics.
- [ ] Schedule nodes by dependencies. Evaluate only the selected callback. Preserve reads used by several consumers, completion-only writes and function return barriers. Map generated compiler diagnostics back to `.al` locations. Separate graph errors, provider errors, Rust compiler errors and domain `Err` results.

**Gate:** `crates/al-rust/tests/pure.rs` and `crates/al-cli/tests/cli.rs`. Build and execute both debug and release artifacts. Compare GCD against an independent oracle including zero inputs. Test empty lists, equal maxima and the largest `U64`. Confirm `Nat` does not wrap. Capture generated source, executable results and mapped negative diagnostics, not just `cargo check` output. The CLI test injects a rustc JSON diagnostic through Cargo’s `RUSTC_WRAPPER` and verifies the source-mapped failure output.

**Verified implementation slice (not Task 7 completion):** `al-rust` lowers the single-module `euclid::gcd` graph, `peak::local_larger` (`core::choose`), and a tested list subset using `List<T>` as `Vec<T>` with `core::map`, `core::fold`, `core::filter` and `core::len`. `core::map` is exercised with empty input, order preservation and duplicates through generated debug/release execution. `core::filter` followed by `core::fold` is also executed in generated debug/release projects with empty, nonmatching and duplicate inputs. GCD runs in debug and release against boundary cases plus an independent 0–63 oracle; generated source maps resolve `euclid::gcd::final` to its emitted line. `len` returns the custom multi-limb `Nat` representation rather than a machine-sized result; generated debug/release tests exercise empty and populated lists, and a record-only entry test verifies nested `Nat` fields are emitted. `core::add` also lowers `Nat` addition with multi-limb carry arithmetic; generated Cargo tests verify a carry beyond 128 bits and nested additions in debug and release. `core::sub` also lowers exact multi-limb `Nat` subtraction with borrow propagation and zero normalization; generated debug/release tests cover borrow through 128 low bits, equal operands and underflow as a contract violation. `core::mul` also lowers exact multi-limb `Nat` multiplication; generated debug/release tests square the largest `U64` value and a four-limb value, verifying 256-bit output and zero normalization. `core::rem` also lowers exact multi-limb `Nat` remainder using long division; generated debug/release tests cover a dividend above 128 bits with a divisor above `U64`, dividends smaller than the divisor, zero dividend and divisor-zero contract failure. `core::lt`, `core::le`, `core::gt` and `core::ge` also lower numeric `Nat` ordering across limbs; generated debug/release tests compare `2^64 - 1` and `2^64` in both directions, then compare values around `2^128` and check equality at both boundaries. A qualified cross-module record type is also accepted in a selected entry signature; the backend emits its referenced record module and resolves the generated type path, verified by generated debug/release execution. When that record contains a `Nat` field, the generated project also emits the `Nat` runtime support and resolves the field type across the generated module boundary, verified by generated debug/release execution. A `core::iterate_while` call in a return expression also schedules its callbacks and emits the runtime helper; generated countdown execution is verified in debug and release. Checked `U64` operations `core::checked_add`, `core::checked_sub` and `core::checked_mul` lower to `Result<U64, Unit>` rather than panicking; generated debug/release tests cover overflow or underflow and exact successful values. Strict Boolean `core::and`, `core::or` and `core::implies` lower after evaluating both operands; generated debug/release tests verify that a domain failure in a normally short-circuited operand still occurs and that backend temporary names do not shadow source nodes. Function `requires` and `ensures` contracts are emitted as runtime checks in both profiles; generated tests verify an accepted call, a failing precondition, and a failing postcondition. The backend also lowers reachable cross-module pure calls and qualified callbacks for supported scalar/list types into one generated Rust library. The `al compile PATH MODULE::FUNCTION [--output DIR] [--release] [--json]` command also builds generated output offline, and a CLI integration test verifies that a synthetic JSON rustc error maps to the originating `.al` node and source location. Integration tests build and execute both paths in debug and release, with dependency module/function/node identities retained in the source map. The tested cross-module nominal-record path supports a dependency record with two scalar fields declared in nonalphabetical order: a dependency function constructs both positionally, and the entry projects them into a weighted result; generated debug/release tests verify the logical field layout, and records are emitted in module-qualified Rust namespaces with fields visible to the crate parent. Another generated debug/release fixture carries an enum and `Result<U64, U64>` inside a cross-module record, canonicalizes the projected enum field to its defining module and executes the Result callback path. A two-hop nested record field that references a third module is also generated and executed in debug and release; other cross-module record layouts remain unverified. `Result<U64, U64>` lowers to Rust `Result`; `core::ok`, `core::err` and `core::case_result` execute the selected callback, with local and cross-module integration coverage in debug and release. A separate generated acceptance fixture places a domain-failing callback in each unselected arm and verifies both Ok and Err routing in debug and release. Payload-free enum operations also lower inside reachable dependency modules without crossing module boundaries: each dependency module's enum names are isolated in generated Rust namespaces, including two modules that both declare `Status`; generated tests exercise this in debug and release. Cross-module enum values now flow through pure dependency calls as arguments and results; generated project tests execute this path in debug and release. A Cargo JSON compiler message for a generated node line maps back to its exact `.al` source-map entry; the CLI integration test injects this diagnostic through `RUSTC_WRAPPER` and verifies the mapped location and node. The CLI now offers `al compile PATH MODULE::FUNCTION [--output DIR] [--release]`: it writes the generated Cargo project and source-map sidecar, builds it offline in debug or release, and translates matching Cargo JSON compiler messages back to the `.al` path, line, column and node identity. CLI integration tests exercise successful generated builds in both profiles and a failed build with a mapped synthetic rustc diagnostic. General `Nat` arithmetic beyond `core::add`, `core::sub`, `core::mul` and `core::rem`, and exact full-language semantics, remain incomplete; foreign nominal types in selected-entry signatures, cross-module nominal-record layouts beyond the tested scalar-field path, provider wiring remains open, so the Task 7 gate is not yet met.

**CLI generated-project path behavior:** The default output directory maps each `MODULE::FUNCTION` component to its own path segment beneath `target/agentlang/`. This avoids collisions caused by flattening `::` to `__`; `default_compile_paths_do_not_collide_for_distinct_entries` covers entries `a::b__c` and `a__b::c`. An explicit `--output` path is unchanged.

**Resolved build-profile coverage:** The CLI resolves `--release` to the backend's `BuildProfile` before lowering. `GeneratedProject` retains that profile, and the CLI uses the returned profile for Cargo's release flag and its JSON/text result; tests cover explicit debug and release selection.

**Checked-region backend boundary coverage:** `BackendRequest` carries the loaded project and matching snapshot, selected execution region, snapshot-derived typed bridge contracts, selected entry, reachable declaration closure and resolved profile into `lower_checked_region`. The boundary rejects a mismatched snapshot/region, incomplete reachable declarations and bridge contracts not present in the checked execution plan. Generated compute requests pass in both profile modes; carrying bridge contracts does not claim cross-domain lowering, which remains unimplemented.

**Reachable type declaration coverage:** Rust generation emits only record and enum declarations reachable through selected function signatures, graph-node results and transitive record fields. An unused record containing an opaque field in the entry module no longer blocks a pure entry, and intermediate `Nat` node results trigger the required runtime support even when the function signature exposes no `Nat`; both generated Cargo projects are compiled in acceptance tests.

**Exact `U64` arithmetic coverage:** Generated debug/release execution verifies that `core::add`, `core::sub`, `core::mul` and `core::rem` preserve values at the `u64::MAX` boundary and fail rather than wrap on overflow, underflow or zero remainder divisor. Checked arithmetic remains a separate `Result<U64, Unit>` path.

**Maximum fold boundary coverage:** A generated `maximum::maximum` fixture uses an AgentLang-local `larger` callback with `core::fold` and `core::choose`. Debug/release execution covers empty input, equal maxima and `u64::MAX`. This validates the pure algorithm path; it does not verify the external provider binding declared by the published `peak::maximum`, which remains outside the confirmed slice.

**Compute-only boundary coverage:** A valid v0.2 relational region is rejected by Rust lowering with a diagnostic at its `.al` function declaration; relational plans remain outside generated Rust.

**Backend failure-stage coverage:** An unbound external function now reports a distinct `provider-resolution` stage and points to its `.al` declaration. Project parse/semantic failures report `graph`, unsupported lowering and missing entries report `lowering`, and Cargo compiler diagnostics retain their `rustc` stage and generated-source mapping. A returned AgentLang `Result::Err` remains a domain value, not a build diagnostic.

**Callback selection coverage:** Generated debug/release tests verify that `core::choose` invokes the selected callback only: its alternate callback fails on a zero-divisor remainder, and is observed to fail only when that branch is selected.

**Dependency scheduling coverage:** A generated debug/release fixture declares a consumer before its producer and verifies the computed result, exercising topological scheduling rather than source declaration order.

**Shared collection-read coverage:** Generated debug/release tests feed one mapped list to two filters, another map and a fold, then verify each result for empty and populated inputs. The Rust lowering borrows list inputs and clones each item into the selected callback, preserving a graph value for all consumers.

**Shared value ownership coverage:** Generated debug/release tests pass the same list parameter to direct and nested helper calls, reuse a `Nat` fold seed after folding, and pass one `Nat` record field to two helper calls. Generated by-value helper/record calls, fold seeds and callback operations preserve reusable graph values by cloning at their ownership boundary; collection operations continue to borrow their list input.

**Function return-barrier coverage:** A generated pure function has a partial-operation node that is not referenced by its return expression. Its debug/release test confirms that the node still executes and fails before the function can return; completion-only provider writes remain outside this backend slice.

### Task 8: Link external operations without coupling the source to Rust

- [ ] Generate the native entry point, marshalling, provider wiring and runtime initialization entirely in the backend. Accept native dependencies only from the approved, versioned provider catalog, never from an application path. Record the provenance of every executable input. Review each provider for domain independence: it must work unchanged for an unrelated application. Reject a guestbook-specific Rust adapter even if it is packaged separately.

- [ ] Specify a minimal separate build profile and lock. Match providers by logical contract revision, signature, behavior, effects, resource grants and conversions. Recheck alias conflicts and linked recursion. Pin the implementation, dependencies and toolchain. Reject missing or incompatible choices; no silent fallback.
- [ ] Run `peak` twice, once with a native unsigned maximum and once with `peak::local_larger`, keeping `.al` identical. Run `alerts` and `order` with deterministic recording adapters. Compare actual ordered external calls as well as return values. No implicit retries.
- [ ] Verify a `.hum`-only change leaves generated Rust and the semantic build key identical. Do not equate that test with bit-for-bit reproducibility of host binaries.

**Gate:** `crates/al-rust/tests/{providers,effects}.rs`. Cover empty versus unavailable input, rejected and uncertain writes, old journal text after a completed mark, and a provider requesting an extra grant. Use the baseline acceptance cases in `workflow.md` and `providers.md`. A build with missing bindings must fail while graph inspection still works. Check that a build can select providers and backends independently.

## E. Relational model and SQL backend

Tasks 9 and 10 implement the first specialized Execution Domain. The relational model is independent of Rust. Work on it can start after A. The integration gate requires the compute backend from D and the drill-down viewer from C.

### Task 9: Define typed relational subgraphs and schema import

- [ ] Specify the versioned `domain` syntax, schema declarations, ordering keys and transaction boundaries. Use ordinary `.al` modules and `.hum` explanations. Keep application queries as graphs, with no ORM or separate handwritten SQL. Define table identities, key relationships, nullability, constraints, defaults and index intent.
- [ ] Model `Relation<T>` as an unordered bag, `OrderedRelation<T>` with explicit ordering evidence, and `List<T>` as a materialized host value. Reject unstable pagination, implicit plan-to-list conversions and ambiguous null placement. Define optional values and three-valued predicates, exact numeric encodings, text collation, timestamp precision and domain failures.
- [ ] Check shared pure functions transitively for SQL compatibility. Include overflow, partial operations, null handling, evaluation order and possible divergence. Reject unsupported specializations with a path to the exact node. Changing one predicate must invalidate both compute and relational artifacts.
- [ ] Import existing SQLite and PostgreSQL schemas read-only into proposed `schema.al` modules with a reviewable mapping report. Flag unknown trigger effects, unsupported types and ambiguous mappings. Re-import must show a diff, protect notes and detect drift. Generate DDL and review migrations separately from build and import.

**Gate:** `crates/al-rel/tests/{plans,types,introspection}.rs`. Use new and existing fixture databases. Verify no import mutations, correct key and type recovery, explicit unresolved cases, invalidation, stable ties, duplicates, null truth tables and rejection of incomplete mappings. Test acceptance for both local and relational uses of the same predicate.

### Task 10: Generate and execute SQL for two dialects

- [ ] Lower selection, projection, basic inner and left joins, filtering, sorting, limits, insertion, update and deletion to parameterized statements. Bind values separately, resolve identifiers against schema objects, map failures to graph nodes and check driver codecs. Make materialization and all reads and writes explicit. No implicit local filtering or per-row queries.
- [ ] Execute transaction regions on one connection with declared isolation. Preserve completion and success dependencies. Test commit, rollback, concurrency and unknown outcomes; no blind retries. Reject unsupported isolation levels, dialect features, lossy conversions and cross-database atomic regions at binding time.
- [ ] Lock each region, backend, dialect version, schema revision, driver, capabilities and bridge mapping. Keep credentials out of locks and traces. Integrate viewer navigation from a compute caller into a query, through its shared predicate and back to the exact caller.

**Gate:** `crates/al-sql/tests/{sqlite,postgres,parity,transactions}.rs`. Execute identical `.al` graphs against real isolated SQLite and PostgreSQL instances. Compare each to independent expectations and to one another: selected rows, deterministic order, nulls, exact boundaries, affected counts, errors and committed state. Check generated parameter bindings and transferred row counts. Capture versions, node maps and outcomes; missing engine coverage is not a pass. Follow the full matrix in `docs/v0.2/relational.md`.

## F. Proof of concept: example implementation of an HTTP server with a guestbook

This exercise tests that the two backends work together on a real application. It is one stage of concept validation, not a standalone language feature or the final product.

### Task 11: Design the application boundary before adding HTTP

The 0.1 core has finite lists and synchronous calls. It does not define a persistent network listener, text formatting primitives or a database driver. Make the server a reusable host that calls `guestbook::app::handle(request)` once per request. The graph chooses routes, validation, store operations, rendering policy, status and redirect. The host owns sockets, lifecycle, request size limits, protocol conversion and shutdown. Host network permissions remain visible in the deployment profile, separate from handler effects. Do not hide a hand-written guestbook behind a single external `serve_guestbook` node.

| Proposed file under `examples/guestbook/src/` | Responsibility |
|---|---|
| `model.al` | Form input, submission values and validation errors |
| `http.al` | Portable request and response values, method and path, form decoding contract |
| `app.al` | `handle`, route selection, status codes and redirect policy |
| `rules.al` | Validate input and define the publication predicate shared by compute and relational callers |
| `schema.al` | Entry row and relation, storage errors, publication flag, identifiers, timestamp, constraints and ordering keys |
| `queries.al` | A `relational` subgraph filters published rows via a shared predicate, orders by creation time and unique ID, limits and collects the page |
| `mutations.al` | Typed insertion and explicit commit, rollback and unknown-outcome handling |
| `page.al` | Render the form, escaped entries, empty state and errors using a generic serializer and optional, validated static resources |
| `text.al` | Narrow pure interfaces for trimming, string length, joining and safe text conversion |

The database driver binds parameters and decodes results. The SQL backend generates statements from the explicit graph; neither component decides which entries are visible. The HTTP host knows how to deliver a request, not which URL accepts an entry. The page serializer knows how to escape text, not which fields or labels to display. Prefer a plain form submission requiring no browser script. If a typed page or storage operation is missing, add its reusable contract and provider before completing this task.

- [ ] Give every file a sibling `.hum` explaining decisions and failure paths. Declare modules under `guestbook::`. Provide `examples/guestbook/AgentLang.toml` plus separate `build.toml` and `build.lock`. Keep native symbols, handwritten SQL and library names out of the graph. Provide a locked profile for each database with separate target selections for compute and relational regions.
- [ ] Before code generation, express the routes with existing `choose`, `case_result`, records and named callbacks. Pass needed context explicitly. Use `fold` for a finite page of entries. Define UTF-8, length units, trimming and context-appropriate escaping in the contract catalog. Identify any actual grammar gap with a minimal failing fixture, not an ad hoc Rust escape.
- [ ] Run the handler without a socket against both SQL profiles. Use controlled fault injection for uncertain responses only; do not count simulated calls as database conformance.

**Gate:** `examples/guestbook/tests/handler.al`, run by a reusable toolchain test runner. Read the graph through the viewer from route to validation, storage and rendering. Verify successful submission writes once, invalid input writes nothing, failed reads do not look like an empty book, and a failed or uncertain append never produces a success redirect or automatic retry.

### Task 12: Run the example and publish a reproducible walkthrough

- [ ] Use a reusable Rust HTTP host such as Axum/Tokio and the generated query and mutation artifacts from E. Keep blocking database work off the async event loop. Use isolated fixtures in tests, a persistent SQLite file by default and an explicit PostgreSQL profile. Bind to loopback by default. No public deployment required.
- [ ] Serve `GET /` with a form and recent entries in stable newest-first order. Accept `POST /entries` with name and message, reject malformed or invalid bodies, commit a valid entry and return `303` to `/`. Show human-readable errors without exposing internals. Include `404`, `405` with `Allow`, oversized input and unavailable storage. Never render submitted text as markup.
- [ ] Deliver `examples/guestbook/README.md` as a from-scratch tutorial: create a project, add modules and notes, inspect links, select providers, build, run, submit through a browser, stop, restart, verify persistence and make a small rule change. Include a source-to-graph walkthrough and exact tested commands. Provide a single `nix run .#guestbook` entry from the repository root.

- [ ] Build and run a clean export containing only `.al` sources and tests, optional `.hum`, declared static resources and declarative metadata. Make only the installed toolchain and locked generic provider packages available, with no checkout of the compiler repository or pre-generated application outputs. Change a route, validation rule and displayed field in `.al` only, rebuild and verify the changed site without changing any provider. A required edit outside AgentLang fails acceptance.

**Gate:** `examples/guestbook/tests/{browser,http}.al` using reusable browser and HTTP test operations supplied by the toolchain. Use a real local socket. Run the same suite with a fresh SQLite file and an isolated PostgreSQL database, changing the build profile only. Submit Unicode and markup as text, refresh after redirect, restart the server and confirm the message remains exactly once. Check concurrent independent submissions, blank input, method errors, ordering and storage failure. Run the same acceptance suite after changing providers where persistence is applicable. Verify no hand edits under `target/` and no handwritten Rust routing policy.

## G. Proof of concept: evaluate the three design goals

### Task 13: Run an end-to-end change exercise

- [ ] Start from the accepted example. Ask an agent to change a rule shared by local checks and the relational filter. Check that both targets change without manual edits to either generated artifact. Review its context requests, affected modules, proposed `.hum` refresh, contract changes, unrelated files touched and final behavior. Attempt one forbidden change to confirm rejection leaves the base intact.
- [ ] Ask a reader to locate the rule and explain why a rejected submission cannot be stored using only explanations. Then have them reveal the same rule in `.al` beside its explanation and return to the original route. Record navigation mistakes, not just successful clicks.
- [ ] Rebuild with another compatible store without changing the algorithm. Then run a separate interoperability experiment with one provider from a second programming-language ecosystem in the same build, using the same logical contract. Record bridge costs, errors and permissions. Two Rust providers or two SQL dialects alone do not demonstrate cross-language library interoperability.
- [ ] For comparative claims, fix tasks, baselines, budgets and pass criteria before trials. Compare ordinary Rust with semantic tooling against AgentLang over repeated independent runs using the same model and hidden behavior tests. Record correctness first, then tokens, retries, review time and regressions. A working demo is not evidence of reduced cost.

**Gate:** `docs/evaluation/guestbook.md` records concrete evidence, failures and limits. Report the integration example from F separately from the agent, human and interoperability trials in G. A working site alone does not establish productivity gains.

## Proposed verification commands

These are interface targets to implement and verify in the indicated milestones. They are not available at the baseline revision.

```sh
nix develop -c cargo test --workspace --locked
nix develop -c al check examples/split-alerts/AgentLang.toml --json
nix develop -c cargo test -p al-sql --locked --test parity
nix develop -c al notes check examples/guestbook/AgentLang.toml --strict
nix develop -c al view examples/guestbook/AgentLang.toml --export target/guestbook.html
nix develop -c al build examples/guestbook/AgentLang.toml --profile examples/guestbook/build.toml --target-db sqlite --locked
nix develop -c al build examples/guestbook/AgentLang.toml --profile examples/guestbook/build.toml --target-db postgres --locked
nix flake check
nix run .#guestbook
```

`nix flake check` should include parser compatibility, graph checks, notes, viewer browser tests, generated execution, isolated SQLite and PostgreSQL conformance, and end-to-end tests for the example. The demo command is for interactive use, not a test that waits forever. Capture logs and the output path for each gate.

## Decisions and remaining scope

**Requirements:** One `.al` per module; cross-module references; separate agent-written human explanations; drill-down and return; multiple execution domains in one graph; Rust for compute; typed relational graphs and SQL for SQLite and PostgreSQL; a proof of concept that includes an example implementation of an HTTP server with a guestbook. No dependency on host libraries in source. No design decision on the binary format is needed.

**Blocks the start:** None for the first multi-file fixture. Agree on the proposed file formats before treating them as stable public interfaces.

**Defaults that can be changed later:**

1. Use qualified names first. Aliases shorten long calls but add another lookup and refactoring rule. Add them only after reviewing the guestbook.
2. Use TOML for `.hum` with localized records. Markdown sections are easier for long prose but need a separate reliable addressing convention. Decide before B.
3. Keep the existing HTML graph viewer and loopback server. Use an embedded WebView shell for `al view` on Linux; keep static HTML export portable. Do not rewrite the graph UI or add editing and synchronization outside the presentation sidecar.
4. Use a reusable HTTP host and SQLite as the default local profile. Both SQLite and PostgreSQL are required for acceptance. A server loop expressed entirely in AgentLang would require stream, cancellation and resource-lifetime semantics before the first page could run. Treat that as a separate language milestone after F.

**Deferred:** Binary interchange, JIT, formal backend equivalence, general asynchronous streams, a public package registry, automatic wrapping of arbitrary libraries and production deployment. None is necessary to verify the first user workflow.

## Coverage check

| Baseline or requested behavior | Accountable tasks |
|---|---|
| `text.md` and grammar: modules, references, stable export and diagnostics | 1–3; include parse/print/parse graph equality in Task 2 |
| `language.md`: graph, types, primitive subset, contracts, effects and rejection cases | 2, 5, 7–8 |
| `docs/v0.2/`: per-region backends, relational semantics, typed transfers and SQL on both engines | 2–3, 5–10, 11–13 |
| `providers.md`: obligations, provider swaps, mixed ecosystems and locking | 8–13 |
| `workflow.md`: proposal, human review, trace interpretation and rollback | 3–6, 13; full trace replay deferred |
| `.hum` freshness, human authorship and non-interference | 4, 6, 8–9, 11 |
| Viewer navigation, both display modes and independent projections | 5–6, 10–11, 13 |
| Application logic in AgentLang, separate infrastructure, clean export and rebuild | 1, 8–12 |
| Proof of concept: example implementation of an HTTP server with a guestbook, durable storage and tutorial | 11–12 |
| Wrong module, stale note, wrong caller, unintended effect, dialect mismatch, false write success | 1–2, 4, 6, 7–8, 9–10, 11–12 respectively |
