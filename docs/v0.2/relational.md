# Relational graphs and the SQL backend

**AgentLang 0.2 design draft.** The [execution domain rules](README.md) apply to both supported target profiles under design: SQLite and PostgreSQL. No SQL backend is implemented yet.

## 1. The source is a graph, not an ORM

A query is a typed AgentLang subgraph stored in an ordinary `.al` module. Repositories may group schemas, queries and mutations by purpose. There is no separate query language for users to maintain, no object identity map, no lazy navigation, no implicit persistence when a field changes and no SQL string evaluator. A join, a write and a transfer to the application must all be visible in the graph.

A logical schema names relations, row types, nullable columns, primary and candidate keys, foreign keys, constraints and index intent. A physical mapping describes the exact target encoding. Schema declarations and resource references use the same qualified identities. Provider-specific table names, drivers and placeholders belong to the build, not to a predicate.

## 2. Operators and materialization

`Relation<T>` is an unordered bag of rows with duplicates. `OrderedRelation<T>` carries explicit ordering keys. `List<T>` is a finite host value. The first two types describe plans. They do not imply that any rows have been fetched. These are new type constructors in the design, not built-ins of 0.1.

| Operation | Semantics and checks |
|---|---|
| `scan` | Introduce a typed table source and record its resource dependency. No immediate I/O |
| `filter` | Apply a checked row predicate. Keep only true rows, preserving duplicates and any defined order |
| `project` | Construct the selected row shape. Preserve ordering evidence only while the required keys remain available |
| `join` | Name both sources and the predicate. Distinguish inner and left joins. Unmatched right-hand fields of a left join become nullable. Do not infer joins from object references |
| `group`, `aggregate`, `distinct` | Make grouping keys, duplicate removal and output types explicit. Discard input order. `count` of an empty input is zero; an aggregate without a defined empty value must return an optional value |
| `order_by` | Specify keys, direction, comparison and null placement. Require a provable total order for reproducible pages, usually with a unique final key |
| `limit` | Select a bounded prefix of a totally ordered plan. Validate a nonnegative, representable limit. Zero yields an empty prefix |
| `collect` | Execute a deterministic ordered plan and return `Result<List<T>, DbError>`. Declare reads of all contributing resources. A relational plan cannot be passed to `core::filter` as a list |
| `insert`, `update`, `delete` | Execute explicit mutations with typed fields and selection predicates. Declare writes and any source reads. Return a contracted result such as affected row count or generated key, never a silent success |

The first implementation must support selection, projection, basic joins, filtering, ordering, limits and all three mutation forms. Grouping, aggregates and distinct have a place in the model; mark unsupported nodes explicitly until implemented. There is no requirement that a backend implement every SQL feature.

A read such as `scan → filter → order_by → limit → collect` should produce one parameterized database statement. `collect` transfers the selected rows, not the whole table. For a scalar result or write count, declare the accepted [`transfer scalar` boundary](scalar-boundary.md) on the compute-side call node. No implicit per-row host callback is allowed.

## 2.1 Scalar result boundary

`transfer scalar` is restricted initially to a direct compute-to-relational call returning `Result<U64, E>` with no callback arguments. It is not a general plan or row materialization operation: `rel::collect` remains the explicit path for `Result<List<T>, E>`. `Result<Option<S>, E>` is deferred, and the clause never means “take the first row.” The relational function must have exact-one scalar semantics, and the selected backend must provide checked, lossless mappings for arguments, `U64` and typed error `E`.

The current partial checker validates call placement and return-type shape and records a scalar transfer point, but does not yet prove exact-one provenance, validate provider codecs or execute the boundary. A passing static check is not backend conformance. See the [accepted boundary specification](scalar-boundary.md).

## 3. Meaning must survive translation

| Issue | Required rule | Example of a rejected shortcut |
|---|---|---|
| Missing values | Represent absence with `Option<T>` and SQL predicate truth with `True`, `False`, `Unknown`. Ordinary nullable comparison propagates unknown. `is_null` and null-safe equality are explicit. A filter keeps only `True` | Treating two nulls as equal in ordinary SQL comparison, or silently treating absence as zero |
| Boolean logic | Use SQL three-valued `AND`, `OR`, `NOT` inside relational predicates. `False AND Unknown` is false; `True OR Unknown` is true. Converting to a host `Bool` requires an explicit policy | Translating `NOT Unknown` to `true` |
| Ordering and duplicates | A bag has neither guaranteed order nor uniqueness. Preserve equal rows until explicit removal. Require deterministic ties and defined null placement for ordered collection | Returning a page sorted only by a non-unique timestamp |
| Numeric range | Preserve the entire declared input domain, ordering, arithmetic and overflow behavior or reject the mapping. Signed 64-bit storage does not cover `U64` or arbitrary `Nat`. Use a verified exact encoding or an explicit narrower domain | Casting a large unsigned identifier to signed `BIGINT`, or storing it as a floating-point number |
| Text, time and encoding | Fix text comparison, collation, timestamp precision, time zone and normalization where observable. Check round trips, including constraints enforced on imported data | Relying on the engine default sort order or truncating timestamps |
| Partial functions | `!pure` is necessary but insufficient for a shared predicate. Check all calls, domain preconditions, evaluation order, null behavior, arithmetic and error behavior | Assuming SQL evaluates a nonzero-divisor test before a division |
| Dialects | Check features on the selected engine, driver and version. Generate a semantics-preserving equivalent or reject with a located diagnostic | Running an unsupported predicate over all rows on the client |

The first release may use a bounded nonnegative ID with the same precise range on both engines. This must be part of the logical schema, not a hidden restriction on `U64`. A portable `is_published` defined once on a non-null Boolean field may be specialized both for local validation and for a database filter. Any edit to it invalidates both generated forms.

Parameter values use driver bindings, never text interpolation. Identifiers come from resolved schema objects, not runtime string parameters. Generate parameter order, codecs and error mapping with the target artifact. A diagnostic identifies the module, function, node, missing capability and target. Do not include credentials or sensitive values.

## 4. Transactions, errors and effects

A transaction region names its database resource, required isolation, statements, success criterion, rollback paths and result. Bind all participating operations to one transaction context. Preserve data and completion dependencies. `after` orders completion, including an `Err`; a success branch is required before a dependent write or commit. Reject a cross-database atomicity request in the first profile.

The following are observable outcomes, not interchangeable implementation errors:

- A read succeeds with zero rows or fails with a typed error. A failed read is not a successful empty page.
- An accepted mutation is not durable success until commit is confirmed. Roll back a rejected operation where possible and report whether non-commit is established.
- If confirmation is lost and commit cannot be ruled out, return an unknown-outcome error. Never automatically replay a non-idempotent mutation. An ordinary HTTP redirect is not a commit record.
- A target that cannot provide the requested isolation must fail binding, not silently downgrade it. Confirm that the behavior under concurrent access matches the declared isolation contract, not merely a similarly named setting.

External actions outside the database are not rolled back by database rollback. Reject implicit inclusion of such effects in an atomic group. Imported triggers, views, defaults and stored routines can introduce reads, writes or nondeterminism. Model them conservatively and require review; unknown effects do not satisfy a restricted declaration.

## 5. New and existing databases

For a new database, derive target DDL and a reviewable migration plan from the logical schema. Show destructive or lossy changes separately. A normal program build, graph inspection or schema import never applies a migration. Deployment may apply a specifically approved and versioned plan.

For an existing database, use a read-only catalog connection to import schema metadata into a proposed `schema.al` and a mapping report. Capture keys, relationships, constraints, indexes, defaults, physical types, nullability, collation and observable side effects. Leave ambiguous or unrepresentable constructs unresolved. Do not import table contents, credentials or executable database code as application logic. Review the proposal before binding it. Re-introspection must produce a diff, not overwrite reviewed modules or `.hum` notes. Detect schema drift against the locked revision before execution.

## 6. Conformance on real engines

Use isolated databases on real SQLite and PostgreSQL engines. Keep the source graph, fixtures and expected results fixed; change only the selected build profile. Compare each engine with independently specified expected values as well as with the other engine. Matching SQL text, successful parsing or identical mistakes on both engines are insufficient.

| Case | Required evidence |
|---|---|
| Same predicate locally and remotely | Matching selected IDs, including equal sort keys, false rows and an empty page; filtering and limit remain in the generated statement |
| Missing values and joins | Three-valued truth cases, duplicates and unmatched left joins, with explicit null ordering |
| Range and dialect boundaries | Exact round trips at declared limits; explicit rejection for unsupported operations, types and isolation; no hidden host transfer |
| Changes | Insert, update and delete counts plus actual state before and after commit, rollback, failure and concurrent transactions |
| Existing database | Import without mutations, review unresolved mappings, detect a later schema change and leave human notes intact |
| Diagnostics | Parameterized SQL and node map without sensitive data; a changed shared predicate reaches every affected host and SQL artifact |

Record engine and driver versions, selected capabilities, lock identities and per-case outcomes. A skipped engine is missing evidence, not a portability pass.
