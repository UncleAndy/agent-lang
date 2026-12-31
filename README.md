# AgentLang

**English** · [Русский](README.ru.md)

AgentLang is a programming language designed for collaboration between AI agents and people. We want to make it easy for agents to write and modify programs and for people to understand the algorithms and review changes. A single program should be able to combine libraries from different programming languages without tying the algorithm to a particular implementation.

**Design stage:** [0.2 execution domains](docs/v0.2/README.md) extend the [0.1 core](docs/v0.1/README.md). The repository contains a specification, a machine-readable grammar, four example programs, a partial semantic checker and a local interactive graph viewer. There is no general-purpose compiler or runtime yet.

## One program, three goals

The program is a **typed graph**. Each operation has named inputs or references to values, a result type and a declared set of effects, such as reading a sensor or writing to a journal. The `.al` text and the diagrams are different views of that graph.

### Make programs easy for agents to write and change

An agent should be able to ask what produces a value, which functions use it and what a proposed change would affect. With that context, it can add or replace a set of connected operations in one edit. The proposed validation rules check types, dependencies and permitted effects before the edit is accepted. A change to the requirements should be visible separately from a change to the implementation.

### Make algorithms easy for people to inspect

The viewer opens in **Explanations only** mode. At the top level, blocks use titles and short explanations from `.hum` files, such as “Show the latest published messages”. Choose **Explanations + code and details** to keep those descriptions alongside the AgentLang source, types and contracts.

Both modes work in either projection. The flowchart shows what happens next. The dataflow diagram shows where a value came from. Opening a block does not switch modes.

### Reuse libraries across language ecosystems

The program says what an external operation must do. A separate build configuration chooses how to do it. For example, one build could pair a Rust library for reading sensor data with a Go implementation for saving results. Each adapter must preserve the declared types, errors and effects. An agent could choose among compatible implementations, including one written in AgentLang, without rewriting the caller.

## One graph, several execution domains

An **Execution Domain** describes where a subgraph runs and which operations it supports. In the proposed design, a single build can compile the request handler through the Rust backend and its relational subgraph through the SQL backend. The application defines filtering, joins, ordering and updates explicitly in `.al`. There is no ORM. SQLite and PostgreSQL are the first planned SQL targets. The generated SQL is a build artifact, not a second source to maintain.

Application logic stays in AgentLang. A repository may also contain infrastructure such as Nix, CI and deployment scripts, as well as declared resources such as stylesheets. None of them may implement application policy.

## A small example: zero or no write?

[alerts.al](docs/v0.1/examples/alerts.al) counts sensor readings strictly above 10. The distinction between an empty batch and a failed read matters: writing zero after a failed read would erase the previous summary.

```text
fn run() -> Result<Unit, Fault> !{read(samples), write(summary)} {
    @batch: Result<List<U64>, Fault> = load();
    @report: Result<Unit, Fault> = core::case_result(@batch, &publish, &propagate);
    return @report;
}
```

`case_result` invokes exactly one of the two functions. On success, `publish` counts the readings and writes the result, even when it is zero. On failure, `propagate` returns the error without calling the writer.

| Read result | What gets written |
|---|---|
| `Ok([9, 10, 11, 11])` | `2` |
| `Ok([])` | `0` |
| `Err(Unavailable)` | Nothing |

[Follow the branches](docs/v0.1/graphs/alerts-flow.svg) · [Trace the values](docs/v0.1/graphs/alerts-data.svg)

To explore all four examples, open [the standalone viewer](docs/v0.1/graphs/index.html) locally in a browser. Select a block to see its source. The viewer labels are in Russian; the values are worked examples, not runtime traces. From the repository root, start the live project viewer with `nix develop -c cargo run -p al-cli -- view examples/split-alerts`. On Linux with a graphical session, this opens an embedded WebView; in a headless session, it keeps the loopback HTTP viewer available. The viewer automatically creates `examples/split-alerts/agentlang-presentation.json` on the first node move, saving subsequent positions there; `.al` and `.hum` remain unchanged. Static HTML export is still available with `al view --export PROJECT OUTPUT [--layout FILE]`.

## What we are working on

The first milestones cover multi-file projects, optional `.hum` explanations, graph navigation and the Rust and SQL backends. One proof-of-concept exercise will be an **example implementation of an HTTP server with a guestbook**. It will test whether the same application graph works with SQLite and PostgreSQL. Separate trials will evaluate agent editing, human review and reuse of libraries from different ecosystems.

- [Execution domains](docs/v0.2/README.md), [relational graphs and SQL](docs/v0.2/relational.md), and [how to read a cross-domain query](docs/v0.2/text.md).
- [Language reference](docs/v0.1/language.md): types, iteration, contracts and the order of effects.
- [Text format](docs/v0.1/text.md) and [grammar](docs/v0.1/agentlang.lark): how to represent the graph in a file.
- [Human workflow](docs/v0.1/workflow.md): a change from request through review and acceptance.
- [External operations and providers](docs/v0.1/providers.md): how to combine and replace implementations.

## License

[MIT](LICENSE)
