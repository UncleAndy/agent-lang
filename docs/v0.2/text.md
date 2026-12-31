# Text, navigation and review across domains

**Accepted 0.2 design.** The `domain compute` and `domain relational` clause syntax and placement, plus the `transfer scalar` call-site suffix, are accepted. The parser implements these forms and preserves 0.1 compatibility. The scalar boundary has partial static checking only; exact-one provenance and backend mappings are not proven and no runtime bridge exists. The relational operators and schema fragments below remain design examples; they are not yet a runnable relational implementation.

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

The accepted grammar change for an ordinary function is an optional `domain` clause after its effects and before its contracts. The clauses `domain compute` and `domain relational` refer to semantics, never to a physical target such as `rust` or `postgres`. A relational operator requires a relational region; an unannotated function containing one is inferred as relational. A compatible unannotated pure helper may be specialized at a relational call site. Schema declarations, ordering keys, transaction regions and their syntax are not specified by this grammar and remain outside the implemented subset.

## What an agent edits

When the publication rule changes, start at `guestbook::rules::is_published`. Ask for all call sites and their domains, not just local file references. Show affected contracts, effects, query shapes and generated targets. Stage one change with updated examples. Revalidate both local and relational specializations. A helper that introduces an unsupported operation must fail at its relational use with a path back to the changed definition. Do not hand-edit SQL, duplicate a predicate or insert an implicit fetch.

## What a person sees

Open the project at its highest level. A person should see “Read the latest messages” and “Show the guestbook”, not a list of module paths. Use the titles and short descriptions from the matching `.hum` files directly on the blocks. A reader should not have to click each block to discover its purpose. Keep longer explanations of why a decision matters available on selection.

The viewer has exactly two display modes:

| Mode | On the graph | When a block is selected |
|---|---|---|
| **Explanations only** (default) | Plain-language descriptions, questions, branch labels and outcomes. Preserve the actual connections and distinguish failures from empty results. | Show the rationale and consequences in words. Do not reveal code, node IDs, raw signatures or backend details, even on hover. |
| **Explanations + code and details** | Keep the same descriptions. Add symbols, types, effects and domain information alongside them. | Show the corresponding `.al` source, exact conditions, contracts, ports and source location. If a build exists, offer read-only generated statements and parameter types with sensitive values hidden. |

A **projection** selects the question: control flow shows which action follows a decision; dataflow shows the origin and destination of a value. **Depth** selects how much of the graph is expanded. Neither changes the display mode. Switching modes preserves the current projection, call site, selection, expanded blocks and viewport. Drilling down, going back and moving up keep the chosen mode. Apply the same rules to the keyboard-accessible outline.

Explanations are not executable specifications. If a note is missing or stale, mark it in plain language. Use a neutral, factual label derived from the graph and mark it as auto-generated. Do not invent an intention, present an outdated note as current, expose raw symbols or types in explanations-only mode, or show a generic “Description unavailable” placeholder. The graph determines the branches, dependencies and effects in both modes.

### Walkthrough: one block in both modes

1. In **Explanations only**, open “Read the latest messages”. Follow “Keep published messages” → “Put the newest first” → “Take the requested number”. Back in the handler, check that “No messages yet” and “Could not load messages” are distinct outcomes.
2. Select “Keep published messages” and switch to **Explanations + code and details**. Keep that title visible. Show `guestbook::queries::recent/@visible`, the filter expression and its callback `guestbook::rules::is_published`. Enter the callback to inspect its condition. Back returns to this particular filter input. Up goes to the containing scope.
3. Follow `@source → @visible → @ordered → @page → @rows`. The first four describe plans. `collect` executes the read. Show the requested limit separately from the measured result size. With a build selected, link the generated SQL clauses to their source nodes. Without a build or database connection, keep the logical graph available.
4. Switch back to **Explanations only** without losing the selected block. Follow a submission from validation to saving the message. The diagram should make it clear that only a confirmed save leads to success, even without exposing the transaction syntax.

Sidecar `title` and `why` values are plain text, not HTML or Markdown. The viewer renders them as text and escapes markup characters; tags and links are never interpreted or fetched. Prose fields may use line feeds and tabs; metadata fields reject all control characters. Other disallowed control characters are reported by `al notes check` and fail strict note validation. Explanations remain display-only and cannot affect semantic checking or generated program inputs.

An anchor rename must be explicit in the same `.hum` file. For example:

```toml
[[rename]]
from = "publish/@old_check"
to = "publish/@visible_check"
```

The loader applies an exact `from` → `to` mapping to note targets in memory only; it does not rewrite the sidecar or infer a nearby target. Duplicate sources, empty paths and no-op mappings are invalid. A destination that does not exist remains an orphan warning. The mapped note still needs a current semantic revision before it is considered verified.

`al notes diff CURRENT.hum PROPOSED.hum` prints a read-only line diff between two caller-supplied files. It does not generate explanations, validate anchors, merge the proposal or rewrite either file. After reviewing and applying a proposal, run `al notes check` against its project.

## What counts as evidence

The proof-of-concept exercise is an **example implementation of an HTTP server with a guestbook**. Build the same application graph against both database targets. Verify its behavior through a browser, then use the graph to explain which rule controls visibility. Keep the engine comparison, human navigation exercise, agent editing trial and cross-language provider experiment as separate results. This is an acceptance scenario, not a claim that a server or editor is available.
