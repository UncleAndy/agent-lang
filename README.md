# AgentLang

**English** · [Русский](README.ru.md)

AgentLang is a programming language designed for collaboration between AI agents and people. We want to make it easy for agents to write and modify programs and for people to understand the algorithms and review changes. A single program should be able to combine libraries from different programming languages without tying the algorithm to a particular implementation.

**Status: [language design draft 0.1](docs/v0.1/README.md).** The repository contains a specification, a machine-readable grammar, four example programs and an interactive graph viewer. There is no compiler or runtime yet.

## One program, three goals

The program is a **typed graph**. Each operation has named inputs or references to values, a result type and a declared set of effects, such as reading a sensor or writing to a journal. The `.al` text and the diagrams are different views of that graph.

### Make programs easy for agents to write and change

An agent should be able to ask what produces a value, which functions use it and what a proposed change would affect. With that context, it can add or replace a set of connected operations in one edit. The proposed validation rules check types, dependencies and permitted effects before the edit is accepted. A change to the requirements should be visible separately from a change to the implementation.

### Make algorithms easy for people to inspect

A flowchart answers **what happens next?** A dataflow diagram answers **where did this value come from?** The reader can switch between those questions, follow a branch and inspect the exact operation and its contract. The goal is to review the algorithm without having to read the code generated for a particular platform.

### Reuse libraries across language ecosystems

The program says what an external operation must do. A separate build configuration chooses how to do it. For example, one build could pair a Rust library for reading sensor data with a Go implementation for saving results. Each adapter must preserve the declared types, errors and effects. An agent could choose among compatible implementations, including one written in AgentLang, without rewriting the caller.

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

To explore all four examples, open [the standalone viewer](docs/v0.1/graphs/index.html) locally in a browser. Select a block to see its source. The viewer labels are in Russian; the values are worked examples, not runtime traces.

## What we are working on

The current work is to define which changes an agent can make safely, how people can inspect those changes, and what a library must guarantee to be interchangeable. The examples give us concrete cases to test those rules against. Whether this approach reduces editing effort or review errors is still an open question.

- [Language reference](docs/v0.1/language.md): types, iteration, contracts and the order of effects.
- [Text format](docs/v0.1/text.md) and [grammar](docs/v0.1/agentlang.lark): how to represent the graph in a file.
- [Human workflow](docs/v0.1/workflow.md): a change from request through review and acceptance.
- [External operations and providers](docs/v0.1/providers.md): how to combine and replace implementations.

## License

[MIT](LICENSE)
