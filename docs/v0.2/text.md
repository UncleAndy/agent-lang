# Text, navigation and review across domains

**Design draft 0.2.** The [architecture](README.md) and [relational rules](relational.md) define the requirements. The notation below is a candidate, not a released grammar. It does not change the meaning or acceptance of any 0.1 file.

## Keep the query in its own module

An application can keep `schema.al`, `queries.al` and `mutations.al` next to their `.hum` explanations. Each is an ordinary module with qualified references. The storage layout is optional: a directory does not determine a domain. The separate resource is the **AgentLang subgraph itself**, not a second source file containing SQL.

| Module | Responsibility |
|---|---|
| `guestbook::schema` | Logical entry shape, relation identity, unique ID, publication flag and creation time |
| `guestbook::rules` | One pure `is_published` predicate, used both locally and by a relational filter |
| `guestbook::queries` | Selection and deterministic pagination, including the point of materialization |
| `guestbook::mutations` | Insert policy and transaction outcome |
| `guestbook::app` | Handle a request and branch on the typed result |

For this example, assume `Entry` has non-null fields `published: Bool`, `created_at` with a defined timestamp precision and `id` with a unique, exactly represented integer key. `guestbook::schema::entries` is the logical resource. The proposed schema accessor `entries()` supplies a plan source, not a database read. `DbError` names the shared error type. The example shows fragments from two modules; the schema, key declarations and driver binding are not a runnable project.

```text
agentlang 0.2;
module guestbook::rules;

fn is_published(e: guestbook::schema::Entry) -> Bool !pure {
    return e.published;
}
```

```text
agentlang 0.2;
module guestbook::queries;

fn recent(n: U64) -> Result<List<guestbook::schema::Entry>, guestbook::schema::DbError>
    !{read(guestbook::schema::entries)} domain relational
    requires core::le(n, 100u64);
{
    @source: Relation<guestbook::schema::Entry> = guestbook::schema::entries();
    @visible: Relation<guestbook::schema::Entry> = rel::filter(@source, &guestbook::rules::is_published);
    @ordered: OrderedRelation<guestbook::schema::Entry> = rel::order_by(@visible, &guestbook::schema::newest_first);
    @page: OrderedRelation<guestbook::schema::Entry> = rel::limit(@ordered, n);
    @rows: Result<List<guestbook::schema::Entry>, guestbook::schema::DbError> = rel::collect(@page);
    return @rows;
}
```

`newest_first` stands for a checked ordering specification: `created_at` descending, then unique `id` descending. It is not a host comparator invoked per row. The page size bound of 100 is an example contract, not a language constant. A compute caller must check it before calling. The source, filter, ordering and limit are plan operations; `collect` executes the read. Changing the deployment from SQLite to PostgreSQL requires no change to these modules.

The proposed grammar change for an ordinary function is an optional `domain` clause after its effects and before its contracts. The clauses `domain compute` and `domain relational` refer to semantics, never to a physical target such as `rust` or `postgres`. A compatible unannotated pure helper may be specialized at a relational call site. Schema declarations, ordering keys, transaction regions and the full grammar require their own review before version 0.2 can be accepted as syntax.

## What an agent edits

When the publication rule changes, start at `guestbook::rules::is_published`. Ask for all call sites and their domains, not just local file references. Show affected contracts, effects, query shapes and generated targets. Stage one change with updated examples. Revalidate both local and relational specializations. A helper that introduces an unsupported operation must fail at its relational use with a path back to the changed definition. Do not hand-edit SQL, duplicate a predicate or insert an implicit fetch.

## What a person sees

1. Open a route in the control view and find the call to `recent`. Its collapsed block shows `relational`, the resource read, parameter bound, possible failure and the returned list type. A backend label appears only when a build profile is selected.
2. Enter the block to follow `source → visible → ordered → page → rows`. The first four are plans. The final edge crosses to a materialized result. Show the amount of data requested separately from any measured result size.
3. Enter the filter to inspect `is_published` and its `.hum` rationale. Use Back to return to this particular filter port, not to another caller of the same function. Retain the current view, zoom and position. Up navigates to the containing scope.
4. Inspect the target statement and parameter types as read-only build output, with links from emitted clauses to the source nodes. Hide sensitive values. If the selected target cannot lower an operator, mark the exact node and show why. The logical graph remains inspectable without a database connection.
5. Follow the result back to the handler. Confirm that zero messages and a failed query take different paths. On submission, inspect validation, the transaction boundary, the commit decision and handling of an unknown outcome. No success response may depend solely on `after`.

## What counts as evidence

The proof-of-concept exercise is an **example implementation of an HTTP server with a guestbook**. Build the same application graph against both database targets. Verify its behavior through a browser, then use the graph to explain which rule controls visibility. Keep the engine comparison, human navigation exercise, agent editing trial and cross-language provider experiment as separate results. This is an acceptance scenario, not a claim that a server or editor is available.
