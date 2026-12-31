# AgentLang 0.2: execution domains

**Accepted 0.2 design; implementation incomplete.** One AgentLang program can contain subgraphs that run in different places. Each subgraph has an **Execution Domain**: the rules that determine which operations it may use, what its values mean and how it exchanges them with the rest of the program. A backend translates a checked subgraph for a particular target. A provider supplies a specific external operation or connection. These are three different decisions.

This accepted design extends the [0.1 core](../v0.1/language.md), [text format](../v0.1/text.md), [provider model](../v0.1/providers.md) and [review workflow](../v0.1/workflow.md). The 0.1 grammar and examples remain the compatibility baseline. New domain rules take precedence for 0.2. The [accepted 0.2 grammar](agentlang.lark) defines domain placement and the `transfer scalar` call-site suffix; the [text and review guide](text.md) gives examples. The [relational specification](relational.md) defines requirements for the first specialized domain, which is not implemented yet. The accepted [scalar result transfer](scalar-boundary.md) has partial static checker support only; there is no relational backend or runtime bridge.

## 1. A single program, more than one backend

Consider a request for the most recent published messages. The handler checks the page size, the database filters and orders rows, and the handler renders a page. There is one source graph and two compilation targets, not two separately maintained implementations of the rule for visibility.

```text
                   checked AgentLang project
                      /                  \
           compute regions           relational regions
            Rust backend                SQL backend
           host executable       parameterized statement + codecs
                      \                  /
                   typed call and return boundary
```

| Domain | Logical work | First targets |
|---|---|---|
| `compute` | Application logic, finite iteration, validation, handling a result | Rust as an intermediate target, then a native executable |
| `relational` | Table sources, joins, predicates, aggregates, ordering, bounded retrieval and changes | Parameterized SQL for SQLite and PostgreSQL |

The graph identifies **what** must execute in a domain. A build profile chooses **how**. Neither the implementation language of the compiler nor the destination of one region fixes the destination of other regions. A future machine-code backend may replace Rust without touching the relational part. Browser or GPU domains require their own semantics before admission; they are not implicit capabilities of this draft.

## 2. Rules for a checked graph

1. Resolve the whole project before partitioning it. Keep the 0.1 rules for module identity, types, effects, dependency order, conditional callbacks and contracts. A file is a module, not a compilation target. A region may call functions defined in other files. Its placement follows semantics, not directory names.
2. Give every operation occurrence one domain. An ordinary 0.1 body defaults to `compute`. An explicit relational region or a relational operator requires `relational`. Specialize a shared pure function at each use site only after checking its entire reachable body for that domain. Preserve a common source identity for every specialization. Ambiguous or incompatible placement is a diagnostic, not a heuristic move.
3. For each region record typed inputs and outputs, declared effects, resources, obligations, and source locations. An edge crossing a domain must be an explicit boundary operation. It specifies value encoding, result and error decoding, transaction context and allowed transfer. A relation is a plan, never a host list or a transferable cursor.
4. Distinguish plan construction from execution. Passing a value as a bound parameter is not a database write. Executing a read or mutation is an effect of the caller. Propagate effect bounds through conditional calls, preserve `after` and return barriers, and evaluate only the selected branch. A failure is never an empty list or a successful write.
5. Resolve a backend and all required providers for each region as a compatible set. Check operator coverage, bridge types, resource aliases, permissions and transaction support before emitting artifacts. A missing capability fails the selected build. It must not move a filter to the host, weaken isolation, broaden a grant or introduce an extra network hop.
6. Preserve the observable result, defined failures, termination obligations and external effect order of the source program. An optimizer may fuse a chain into one statement, but cannot turn a bounded request into an unbounded host transfer or issue an additional observable query for each returned row.

For each region `R` and target `T`, require `required(R) ⊆ capabilities(T)`. For each accepted input `x`, the decoded observations of `T(R)` must be allowed by the source semantics of `R(x)`. Capability matching is a static prerequisite, not a proof of equivalence. Verify the actual target and drivers against the [relational conformance cases](relational.md#6-conformance-on-real-engines).

An agent may rank feasible target sets. It cannot resolve a capability failure by changing the program. The lock records the source snapshot, region identities and domains, backend versions, driver and provider identities, schema revision, dialect features, encoding policies and target constraints. Keep secrets outside the lock. Validate the deployed engine and schema against these constraints before use. Changing the SQL dialect changes the build record, not the algorithm.

## 3. What belongs in a project

| Responsibility | Source of truth | Boundary |
|---|---|---|
| Application behavior | `.al` modules, including private logic, tests, typed queries and mutations | No handwritten Rust, Python, JavaScript or executable strings implementing application policy |
| Human explanation | Optional matching `.hum` files | Display only; never a grant, condition or compiler input |
| Specialized resources | Declared formats such as static HTML, CSS or regular expressions | Use a defined interface and validation appropriate to that format. No executable callbacks or business rules hidden in templates |
| Build and deployment | Nix, Docker, CI configuration and deployment scripts | May build, package, provision, migrate or deploy. They may not implement runtime decisions or inject application behavior |
| Libraries and infrastructure providers | Independently reusable components behind typed contracts | May use other languages. An application-specific native helper is not a reusable provider |
| Generated artifacts | Host code, SQL, binding tables, schema differences and source maps | Inspect and regenerate. Never require an author to edit them |

This is a boundary on **responsibility**, not a ban on file extensions in a repository. A deployment script can apply a reviewed migration, but it cannot decide which guestbook entries a reader sees. A tool may inspect an existing database, but application queries are authored as AgentLang graphs, not embedded SQL, mandatory `.sql` files or application-specific stored procedures. Infrastructure approval and live database access are independent of permission to inspect a graph.

## 4. How the graph opens

The viewer opens the top-level graph in **Explanations only** mode. The main content of each block is its human-readable title and purpose from the matching `.hum` file. **Explanations + code and details** adds the source and technical facts without replacing that explanation. The two modes are independent of control flow versus dataflow and of navigation depth. See [display rules and a worked example](text.md#what-a-person-sees).

For the simple local workflow, run `al view PROJECT` (or run `al view` from the project directory). It starts a loopback-only viewer and opens the browser automatically on Linux desktops when `xdg-open` is available; otherwise it prints the local URL. Moving any flow or data node by its move handle or with the arrow keys automatically creates `agentlang-presentation.json` on the first move and saves subsequent positions in the project directory. The separate, schema-versioned file does not modify `.al` or `.hum`. Flow and dataflow coordinates are independent and keyed by stable `module::function::node` addresses (the function-return barrier uses the `@return` suffix). Static `--export` remains available for portable read-only HTML; it can load a saved layout with `--layout agentlang-presentation.json`. Unknown addresses are retained when the sidecar is loaded and saved again, so temporary graph changes do not erase placements for nodes that may return.

## 5. Proof of concept

The **example implementation of an HTTP server with a guestbook** is one proof-of-concept exercise, not the product or an HTTP feature of the language. It comes after both backends and is followed by separate evaluation of agent editing, human review and ecosystem reuse.

Use a generic HTTP host for connection lifecycle. The application graph handles routing, validation, selection of visible messages, insertion and response policy. Build the same graph twice, once with SQLite and once with PostgreSQL. Trace a request from handler to query and back in the viewer, then change a shared predicate without editing generated SQL or native code. A failed write must not produce a success redirect. A failed read must not render an empty guestbook.

Passing this exercise demonstrates integration for those cases only. Reduced editing cost, better human comprehension and interoperability of libraries written in different languages require independent evidence. Two SQL dialects alone do not establish all three claims.
