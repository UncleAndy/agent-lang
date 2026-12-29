# AgentLang 0.1

> [0.2 extension: Execution domains and multiple backends per program](../v0.2/README.md). This document remains the 0.1 baseline.

**Language design draft for review.** This package specifies a portable graph language, its first textual notation and the human decisions around a change. It does not claim a compiler, editor or library distribution exists.

The design has one source of meaning: the typed algorithm graph. A human can follow decisions as a flowchart, inspect values as a dataflow diagram or review the text. An agent can change a small subgraph. A build can replace an entire library without modifying that subgraph.

## Choose a starting point

| Question | Document |
|---|---|
| What would I actually do as a human? | [Walk through a change](workflow.md) from a requirement to approval, testing and rollback |
| What does a graph mean? | [Language reference](language.md): typing judgments, evaluation, iteration, effects, contracts and invalid programs |
| How do I write and exchange it? | [Text format](text.md) and [machine-readable grammar](agentlang.lark) |
| How can different ecosystems work together? | [External operations and providers](providers.md): adapters, selection, bridges and locked builds |

## Read the examples

| Module and entry | What to look at |
|---|---|
| [alerts::run](examples/alerts.al) | A failed read must skip the writer. An empty batch must write zero. The two outcomes have different control paths |
| [euclid::gcd](examples/euclid.al) | State changes through an iterator. The graph has no back edge |
| [order::snapshot](examples/order.al) | A write waits for a read even though it does not consume the value |
| [peak::maximum](examples/peak.al) | The same external contract can be fulfilled by a native maximum or an ordinary AgentLang graph |

## Design boundary

The architectural requirements are independent control and data views of the same program, explicit resource effects, iterator-based repetition, no source dependency on a host library, and a build capable of combining implementations from different ecosystems. The language of the compiler, the compilation target and the libraries used for a particular build are independent. A direct native backend is allowed. Selecting an implementation is a constrained build decision that can be delegated to an agent.

The particular `.al` spelling, core type set, finite list profile, named callbacks, conflict rule and contract fragment are proposed choices for review. They define this draft precisely, not permanent restrictions on the language. The core, interchange and binding rules take precedence over illustrative cases. A complete implementation must pass all applicable layers; a syntax reader may claim only parsing support.

Binary interchange, a portable digest encoding, native calling conventions, a provider manifest file syntax, proof tooling and UI layout are not specified. Runtime traces, review decisions and machine-specific lock records remain separate from the source text.

## Check syntax independently

With Python and Lark installed, run this from the directory containing the grammar. The check constructs a parser from the published rules, parses every example and reports its node count. It does not run the programs or check types.

```python
from pathlib import Path
from lark import Lark

parser = Lark.open("agentlang.lark", parser="lalr", lexer="basic",
                   keep_all_tokens=True, maybe_placeholders=False)
for path in sorted(Path("examples").glob("*.al")):
    tree = parser.parse(path.read_text(encoding="utf-8"))
    print(path, len(list(tree.find_data("node"))))
```
