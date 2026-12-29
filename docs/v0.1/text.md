# AgentLang Text Format

> [0.2 extension: Textual representation of a relational subgraph](../v0.2/text.md). This document remains the 0.1 baseline.

**Draft 0.1 | Normative textual interchange**

An `.al` file describes one module. A program is a set of such files. Names come from module declarations, not filenames or directories. The interchange unit contains the complete logical graph of that module. A provider catalog, a resolved build, an edit history, a trace and a canvas layout are separate artifacts. No binary representation is defined here.

The [grammar](agentlang.lark) is the normative syntax in Lark EBNF notation. The start rule is `start`. Keep literal tokens: `requires` and `ensures`, for example, are different even if their subtrees have the same shape. Use the basic lexer or an equivalent tokenization. Reject unconsumed input. The [language rules](language.md) are an additional acceptance condition; parsing alone is insufficient.

## 1. Read a complete module

```agentlang
agentlang 0.1;
module journal_view;

external inspect() -> Text !{read(journal)} variable once;
external mark() -> Unit !{write(journal)} variable once;

fn snapshot() -> Text !{read(journal), write(journal)} {
    @before: Text = inspect();
    @marked: Unit = mark() after @before;
    return @before;
}
```

`@before` names the text produced by a read. The write does not need the text, but must occur after the read. `return @before` selects the old text and waits for the write. Reversing the two node lines preserves the graph. Removing `after @before` changes it and causes a conflict. The identifier `journal` resolves to `journal_view::journal`, not a file path.

## 2. Lexical rules

Use UTF-8 without a byte-order mark. Invalid Unicode is an error. Outside strings, spaces, tabs, CR and LF separate tokens. A `//` comment extends to the next line boundary or end of input. No block comments, indentation rules or line continuation markers exist. Use the longest token at each position. A whole reserved word cannot be an identifier. Names are case-sensitive. The grammar lists every keyword in the `ID` exclusion. Core type names and the namespace `core` are additionally reserved as declarations.

| Spelling | Meaning |
|---|---|
| `name`, `high_2` | ASCII letter or underscore, then letters, digits or underscores |
| `alerts::count_high` | Absolute path with two or more segments. No host package search |
| `@batch`, `@old_value` | Node identifier local to one body. The `@` is part of the token |
| `p.a`, `@next.b` | Record projection; chain left to right |
| `&publish`, `&lib::transform` | Named callback in a combinator slot, not a pointer |
| `0n`, `42n`, `10u64` | Decimal `Nat` or `U64`. Suffix required; no leading zero except zero itself |
| `true`, `false`, `unit` | Boolean and unit literals |
| `"text"` | Unicode text. Escapes are `\"`, `\\`, `\n`, `\r`, `\t`. No raw control characters U+0000 through U+001F |

`Bytes` and lists may be supplied on input ports or produced by operations. They have no literal spelling in this profile. A leading minus, an untyped integer or a value outside `U64` is invalid. ASCII identifiers do not restrict the language of comments, display labels or text data.

## 3. Declarations and references

The version header is mandatory. A reader that does not support it must fail before interpreting the body. The module path introduces the sole namespace of that file. Nested modules use paths such as `company::billing`. All declarations are visible throughout the module. Never resolve a missing name by guessing an import or searching the installed ecosystem.

A bare operation or user type resolves in the current module. For an enum constructor `K::Tag()`, resolve `K` as a type in the current module; `m::K::Tag()` qualifies the type. Reject any call with more than one valid resolution, including an enum constructor colliding with a module function. An operation path ending in a record type constructs that type. Built-in type names are unqualified. `List` and `Result` take exactly one and two arguments respectively. Other types take none. Type and operation declarations cannot share a member name. Within a body, bare value names denote parameters, not operations. `result` exists only in `ensures`.

The surface forms are summarized below. The notation in the left column is schematic, not extra grammar.

| Form | Meaning |
|---|---|
| `record Name { field: Type, ... }` | Ordered record fields; no trailing comma or semicolon |
| `enum Name { A, B }` | Nullary alternatives; construct with `Name::A()` |
| `opaque Name;` | Declare an abstract, provider-independent value type |
| `external name(...) -> T !... stable idempotent;` | Declare a logical operation. Include both behavior flags. Replace the final semicolon with a braced contract block if needed |
| `fn name(...) -> T !... ... { ... return value; }` | Define a graph with a single return selector and no implicit return |
| `requires predicate;` / `ensures predicate;` | Repeatable Boolean clauses before a function body or inside an external contract block |
| `@id: T = op(args) after @x, @y;` | One typed producer, ordered arguments, optional completion prerequisites |

In an external contract block every clause ends with a semicolon. The closing brace ends the declaration. See [peak.al](examples/peak.al). Repeated effects, repeated parameter names, repeated fields, repeated tags, duplicate order predecessors and duplicate node IDs are errors. Names on effect resources inhabit a separate namespace. Effects on a call are recovered from its declaration. The implementation must display them on request; the caller does not repeat them as annotations that can go stale.

## 4. From text to graph and back

1. Parse each module and collect declarations, parameter positions and signatures. Resolve the assembly as a set. Reject duplicate modules and unresolved paths.
2. Allocate all local node IDs before reading edges. For every argument, record its slot number, source and field path. Preserve repeated data inputs: `core::eq(x, x)` has two input ports. Preserve callback positions separately from ordinary values.
3. Add a directed completion edge from each `after` target to the declaring node. Add a return selector, not an early exit. Validate the union of data and completion edges and the separate call graph. Check the static rules and contracts.
4. For export, write every declaration, ordered parameter, port, callback, contract, node type, explicit order edge and return selector. A reader must recover the same resolved graph after export. A missing provider blocks a build, not a valid text exchange.

A diagnostic identifies at least the file, one-based line and Unicode scalar column, phase, reason and best available module, function and node. For an edge, include its producer and destination slot. For a cycle, show a path back to its start. For an effect conflict, name both nodes and the resource. Never substitute a node based on row position after an edit.

## 5. Stable exchange and revisions

For a stable review rendering, write UTF-8 with LF and a final newline, four spaces inside function bodies and no trailing whitespace. Keep short local names. Sort modules and declarations by their absolute ASCII paths. Within a function emit any ready node with the lexicographically least local ID first, repeating until none remain. Sort effect sets by resolved `(resource, mode)` and `after` lists by ID. Preserve parameter, field, tag, contract, argument and callback order. Do not infer ordering from comments or add redundant `after` edges. String escapes must use their short spellings. Formatting is a review convention, not a digest algorithm.

`parse(print(G)) ≅ G` means equality of resolved declarations, node IDs, typed ports, explicit edges, predicates, behavior flags and return selectors. Comments, whitespace and drawing coordinates are excluded. A lossless editor should retain comments separately. A change to a stable node ID changes the editable graph even when computation is equivalent. A rename in the display layer does not change an ID.

A symbol path names a logical declaration in a snapshot. A revision identifies immutable graph content; a contract revision identifies the signature and behavioral obligations independently of its provider. A project snapshot binds all paths to exact revisions together. Resolve a call against that snapshot, never a moving latest version. Store dependencies, toolchain and provider pins in the build record. Replacing a provider changes the build identity, not the program text. Edit targets use `(base snapshot, module, function, node ID)`; stale bases require comparison before reapplication. Content storage may deduplicate revisions. This draft does not standardize a cross-tool digest encoding, automatic rename tracking or shortened hash syntax.

## 6. Syntax versus meaning

| Edit | Earliest required rejection |
|---|---|
| Change `agentlang 0.1;` to an unsupported version | Header |
| Drop the semicolon after `return @before` | Parse |
| Write `@before: Text = inspect(42);` | Lexical: numeric suffix missing |
| Write `@before: Text = inspect(42n);` | Static: wrong arity |
| Return `@missing` | Static: unresolved reference |
| Write `@marked: Unit = mark() after @marked;` | Static: cycle |
| Use `!pure` on `snapshot` | Static: effects exceed signature |
| Provide only a native routine named `inspect` without the logical contract | Link: not a provider |

The [examples directory](examples/) contains independent modules. No example needs a provider name embedded in the program.
