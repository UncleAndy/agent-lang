# Proposal: explicit scalar result boundary

**Status: proposal for review; non-normative and not implemented.** This document proposes syntax and semantics for the scalar result boundary mentioned in `relational.md`. It does not amend the accepted v0.2 grammar or change the behavior of the checker. The proposal becomes normative only after approval and a separate specification update.

## 1. Problem

The accepted relational design says that a call returning a scalar or write count needs an explicit scalar result boundary. The accepted grammar does not encode that boundary, and the current checker therefore rejects a compute caller of a relational function returning a scalar with `AL4002`. `rel::collect` already has a distinct role: it executes an ordered plan and materializes rows as `Result<List<T>, DbError>`.

The missing rule is a call-site declaration that distinguishes a scalar crossing from a plan or row collection, without implying that arbitrary relational values can be moved into compute.

## 2. Recommended syntax

Add an optional `transfer scalar` clause to a node whose call crosses from a compute caller to a relational callee. Place it after the call and before any `after` clause:

```text
node: NODE ":" type "=" call [scalar_transfer] ["after" NODE ("," NODE)*] ";"
scalar_transfer: "transfer" "scalar"
```

Schematic example; this is not accepted by the current grammar:

```text
agentlang 0.2;
module guestbook::app;

fn record_submission(entry: guestbook::model::Entry) -> Result<U64, guestbook::model::DbError> !{write(guestbook::schema::entries)} {
    @affected: Result<U64, guestbook::model::DbError> = guestbook::mutations::insert(entry) transfer scalar;
    return @affected;
}
```

Here `guestbook::mutations::insert` is a relational function. The annotation belongs to this particular compute-side call site: it declares that the call is a typed cross-domain invocation whose returned value is a scalar result. The example's modules and operations are illustrative, not a runnable fixture.

## 3. Proposed semantics

1. The clause is valid only when the resolved call crosses from a compute region into a relational region. It does not make an operation relational, move a function between domains, or legalize a direct relational operator inside a compute body.
2. The callee must return `Result<S, E>`. `S` must be a scalar with a checked, lossless mapping for the selected backend and bridge; `E` must have a typed error mapping. The first conformance example should be a write affected-row count represented as `U64`, with a closed typed error such as `DbError` decoded without converting failure to success.
3. A relational plan (`Relation<T>` or `OrderedRelation<T>`) never crosses through this clause. A `List<T>` still requires the separate, explicit `rel::collect` materialization point. The annotation cannot mean “take the first row”; a scalar-producing query must establish exactly-one cardinality. Zero-or-one results and `Option<S>` are outside the first proposal and need their own explicit cardinality rule.
4. The checker must resolve and validate the call signature, encode its arguments using declared bridge mappings, execute the callee in the relational backend, and decode the scalar result and typed error. The clause does not authorize an unsupported argument conversion, grant a resource permission, select a provider, or permit a host-side fallback. All conversions and the selected bridge remain visible in the resolved build profile.
5. Effects remain those of the called relational function and propagate to the compute caller. `after` continues to order completion, including an `Err`; it does not establish successful completion. The bridge does not itself commit a transaction or convert an uncertain commit into confirmed success. Success-dependent work still requires an explicit result branch.
6. A missing clause or a clause used with a plan, list, same-domain call, or unsupported scalar remains a located domain diagnostic. The primary location is the call-site node, with the callee declaration as a related location.

## 4. Why this form

A call-site suffix makes the boundary visible where a value crosses, allows two callers of the same relational function to make different choices, and does not add a second function identity or a global promise that all results are transferable. Keeping `rel::collect` separate prevents “scalar” from becoming a synonym for general materialization.

An alternative is a named boundary operation such as `rel::scalar(...)`. That form would wrap a call and could obscure which domain owns execution; it also risks suggesting that taking one row is an ordinary conversion. A function-level declaration would be less precise because the same relational function may be called across the boundary at one site and remain within relational execution at another. The call-site suffix is the recommended option.

## 5. Out of scope

This proposal does not define relational operators, schema syntax, SQL lowering, a complete scalar type catalogue, `Option<S>` cardinality, transactions spanning databases, or general cross-domain record conversion. It does not alter accepted `domain compute` / `domain relational` placement rules. It does not implement a backend or claim that SQLite or PostgreSQL currently supports the boundary.

## 6. Approval points

The recommendation is `transfer scalar` on the compute-side call node, with only exact-one `Result<S, E>` returns initially and no implicit first-row extraction. Please review these choices before the grammar or checker is changed:

- Is the call-site suffix `transfer scalar` the desired spelling and placement, or should the boundary be a separately named operation?
- Is the proposed initial restriction to `Result<S, E>` with proven exactly-one scalar output correct, or should the first version also allow `Result<Option<S>, E>` for zero-or-one results?
- Should the initial scalar mapping be restricted to a small reviewed set (with `U64` write counts as the first required case), or should every type with a checked lossless bridge be eligible from the start?

## 7. Conformance cases required if approved

- Accept a compute caller explicitly transferring a relational `Result<U64, E>` write count and preserve both success and typed failure.
- Reject the same call without the clause and retain an `AL4002` diagnostic at the call site.
- Reject a relational plan, an uncollected list, a scalar query without proven exactly-one cardinality, and an unsupported or lossy scalar mapping.
- Confirm that `rel::collect` remains the only proposed plan-to-`List<T>` materialization path and that its transfer point stays attached to the collect node.
- Confirm that effects, resource permissions, `after`, and transaction outcome semantics are unchanged by the clause; a completed-but-failed call must not be treated as success.
- Confirm v0.1 sources continue to reject the new syntax and that both the published and executable v0.2 grammars accept/reject the same boundary examples after implementation.
