# Scalar result transfer

**Status: accepted AgentLang 0.2 design; implementation is partial.** This specification defines the call-site boundary for a scalar result crossing from a relational region into a compute region. It does not claim that a relational backend, provider codec or runtime bridge exists.

## 1. Syntax

A compute-side node may declare `transfer scalar` after its call and before an optional `after` clause:

```text
node: NODE ":" type "=" call [scalar_transfer] ["after" NODE ("," NODE)*] ";"
scalar_transfer: "transfer" "scalar"
```

Example:

```text
agentlang 0.2;
module guestbook::app;

fn record_submission(entry: guestbook::model::Entry) -> Result<U64, guestbook::model::DbError> !{write(guestbook::schema::entries)} {
    @affected: Result<U64, guestbook::model::DbError> = guestbook::mutations::insert(entry) transfer scalar;
    return @affected;
}
```

The annotation belongs to this call site. It does not assign a domain to the caller or callee, change an operation's execution domain, grant resource permission or choose a provider. AgentLang 0.1 does not admit this syntax.

## 2. Accepted boundary

A scalar transfer is valid only for a resolved direct call from a `compute` region to a `relational` region. The callee must return `Result<U64, E>` with exactly two type arguments and no callback arguments at the boundary. The first supported payload is `U64`, suitable for a write affected-row count. The error remains a typed `E`; a successful result and a failed result must not be conflated.

A relational plan (`Relation<T>` or `OrderedRelation<T>`) never crosses through this clause. A `List<T>` uses the separate explicit `rel::collect` materialization boundary. `Result<Option<S>, E>` and zero-or-one cardinality are deferred. No scalar transfer may mean “take the first row”; a future query boundary must establish exactly-one cardinality. Other payload types remain unsupported until their mappings have checked, lossless behavior on the selected target.

The checker records an explicit `ScalarResult` transfer point on the compute-side call node. It keeps the existing effects, resource checks and `after` completion ordering; the annotation does not imply successful completion, transaction commit or durable mutation.

## 3. Current checker scope

The executable parser and the published v0.2 grammar accept the suffix, and the partial semantic checker currently checks the language version, compute-to-relational placement, direct-call shape, absence of callback arguments and exact `Result<U64, E>` payload shape. It emits a located `AL4002` diagnostic for a rejected boundary. `rel::collect` transfer points remain distinct and attached to their materialization node.

This is not a proof of exactly-one relational provenance or of a lossless target mapping. The checker does not yet validate an `E` codec, encode call arguments, lower a bridge, execute SQL or verify cardinality against a real engine. `al check` therefore remains `partial-semantic`; acceptance here is not backend conformance or evidence that SQLite or PostgreSQL can execute the boundary. A backend must refuse a build until its argument, result, error and cardinality obligations are verified.

## 4. Conformance requirements

- Accept a compute caller explicitly transferring a relational `Result<U64, E>` write count and preserve both success and typed failure.
- Reject an unmarked scalar call, a same-domain call, a call in a relational caller, callbacks at the boundary, a plan, an uncollected list, and any payload other than direct `U64` with a located diagnostic.
- Reject `Result<Option<S>, E>` until an explicit zero-or-one cardinality rule is specified. Never infer first-row extraction.
- Keep `rel::collect` as the distinct plan-to-`List<T>` materialization path and retain its transfer point at the collect node.
- Keep effects, resource permissions, completion ordering and transaction outcome semantics unchanged. `after` orders completion, including `Err`; it does not turn failure into success.
- Preserve v0.1 compatibility: the v0.1 grammar and executable checker reject `transfer scalar`.
- Before claiming backend support, verify exact-one evidence and lossless argument, result and typed-error mappings on each selected real engine and driver.
