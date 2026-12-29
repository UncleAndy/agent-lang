# AgentLang Language Reference

> [0.2 extension: Domain assignment, shared functions and typed boundaries](../v0.2/README.md). This document remains the 0.1 baseline.

**Draft 0.1 | Normative core proposal**

AgentLang describes an algorithm as a typed graph. A program specifies which values a computation needs, which operations may affect the world, and which decisions control execution. It never specifies a host library, calling convention, runtime or instruction set. A text file and a diagram describe the same graph. Neither the order of statements on a page nor the position of a block on a canvas schedules work.

The words MUST, MUST NOT and MAY define conformance to this draft. Examples illustrate the rules. The [text format](text.md) defines how to exchange a graph. [Provider selection](providers.md) defines how to make it executable. The [human workflow](workflow.md) is informative.

## 1. Program model

A program is a finite set of modules with distinct absolute paths. A module declares nominal types, functions and external operations. Each module member has exactly one public name. `core` is reserved. An application selects one qualified function and supplies typed arguments from outside the graph. A library needs no entry point. There is no implicit module initializer, global variable, ambient clock or evaluation on import.

An operation has a signature, a contract and either a graph body or an external obligation. A call names the logical operation. An external node is a call whose body the build must supply. A provider written in AgentLang can discharge the same obligation as a native adapter. The graph cannot discover which one was selected.

Let `Σ(f) = (A₁,…,Aₖ → B, E, P, Q)`. `Aᵢ` are ordered input types, `B` is the result type, `E` is the allowed effect set, `P` is a predicate on inputs, and `Q` is a predicate on inputs and the returned value. A missing predicate is true. The observable meaning includes returned errors, divergence and effects, not just the successful value.

A body is `G = (I, V, D, O, r)`. `I` is the ordered input port list. `V` is a finite set of single-output nodes with unique local identifiers. `D` connects producers to numbered input ports, including field selections. `O` contains explicit completion dependencies. `r` selects the returned value. Literals are constant sources. A producer may feed several ports. A port accepts exactly one source. Every node is part of the invocation, including a write whose result is unused.

The directed graph on `V` induced by `D ∪ O` MUST be acyclic. A second graph connects each operation to its callees and every possible callback, including both alternatives of a branch. It MUST also be acyclic, including after linking AgentLang providers. A recursive definition cannot be hidden behind an external binding. Native implementations may use private recursion consistent with their contract.

### Two projections of a body

The data view projects `D` onto typed ports, preserving argument positions and fan-out. It marks callback slots as references rather than computed inputs. The control view projects readiness constraints from `D ∪ O`, with entry and exit barriers. Draw a fork for incomparable ready operations, not a fictitious priority. A completion dependency must remain distinguishable from a data edge. A branch expands to a decision, two mutually exclusive calls and a join carrying the selected output. An iterator expands to a test and a transition template; a repeated visit belongs to an execution trace, not to a static edge. Either view may collapse a call but must retain its identity, effect summary and exit conditions. Neither projection in isolation is sufficient to reconstruct the whole graph. Every semantic edit updates `G` and regenerates both views.

## 2. Values and type equality

| Type | Exact domain |
|---|---|
| `Unit`, `Bool` | One value `unit`; two values `true`, `false` respectively |
| `Nat` | Mathematical nonnegative integers. No wraparound or implicit machine limit |
| `U64` | Integers from zero through 2⁶⁴−1 inclusive |
| `Text`, `Bytes` | Finite sequences of Unicode scalar values or octets. No implicit Unicode normalization |
| `List<T>` | Finite ordered sequence of elements of one type, possibly empty |
| `Result<T,E>` | Exactly one of `Ok(T)` and `Err(E)` |
| `record R` | Named product with distinct fields, positional construction in declaration order |
| `enum K` | Named finite set of distinct, payload-free tags |
| `opaque H` | Immutable abstract value identified by its logical type and contract, with no accessible fields |

User types are identified by module path and declaration name within a resolved program. Types with equal layouts but different names are distinct. Built-in type constructors compare recursively. There is no subtyping, implicit narrowing, null, pointer identity or implicit exception conversion. The core excludes recursive type definitions and user-defined generics. Type variables in the primitive table are schemas, not source declarations.

Values are immutable. Reading a field is a projection, not an operation on the host. Implementations may share, move or copy storage only if all uses observe the same value. Opaque values cannot expose mutable host handles, destructors with effects or native method names. Shared mutable resources are addressed by logical effects. Linear resources and ownership syntax are outside this profile.

## 3. Static judgments

Build the signature table before checking bodies. Let `Γ` map parameters and node IDs to their declared types. Resolve every name uniquely. Check types in dependency order, not file order. A field path is valid only when every step selects a declared field of a record. A callback is a statically resolved operation reference, not a value that can escape, capture state or be computed at runtime.

```text
Σ(g) = (A₁,…,Aₖ → B, Eᵍ, Pᵍ, Qᵍ)       Γ ⊢ xᵢ : Aᵢ for every i
────────────────────────────────────────────────────────────────── CALL
Γ; Σ ⊢ g(x₁,…,xₖ) : B ! Eᵍ

Γ; Σ ⊢ rhs(v) : Tᵥ ! Eᵥ       Γ(v) = Tᵥ       Γ ⊢ r : B
acyclic(D ∪ O)                 ⋃ᵥ Eᵥ ⊆ E       orderedConflicts(G)
────────────────────────────────────────────────────────────────── BODY
Γ; Σ ⊢ G : B ! E
```

Instantiate each primitive schema by unifying all input types, callback signatures and the annotated output. There must be exactly one solution. `core::err(reason)` obtains its success type from the output annotation. The effect of a higher-order operation includes every potential callback, even one unreachable for a particular input. `!pure` denotes the empty set. A larger declared set is an upper bound, not permission to insert effects absent from the body. An undeclared effect is an error, not a request to broaden the signature.

A `Result` MUST reach a return, a case analysis or a consumer whose signature accepts that result, directly or as part of a value. An ordering edge does not consume an error. Reject an unused result and a result whose only data paths end in discarded values. This structural check cannot prove that a consumer made a good decision. Passing an error as ordinary data never suppresses a later node automatically.

## 4. Core operations

`A`, `B`, `S`, `T`, `E` range over types. `N` is either `Nat` or `U64`, uniform within one signature. `&f` denotes a callback. Except where noted, primitives contribute no effects of their own. All operations below use the `core::` prefix except user constructors.

| Operation | Type and rule |
|---|---|
| `R(x₁,…,xₖ)`, `K::Tag()` | Construct the declared record or enum. `R` and `K` are type paths |
| `ok(x)`, `err(e)` | Inject `T` or `E` into `Result<T,E>` |
| `eq(x,y)` | `T,T → Bool`. Structural equality, including tags and order. Excludes opaque values and types containing them |
| `lt`, `le`, `gt`, `ge` | `N,N → Bool`. Mathematical comparison |
| `not`, `and`, `or`, `implies` | Boolean negation or binary truth functions. Arguments are strict |
| `add`, `sub`, `mul`, `rem` | `N,N → N`. Exact arithmetic. Result must fit `N`; remainder requires nonzero divisor. Otherwise a contract violation |
| `checked_add`, `checked_sub`, `checked_mul` | `U64,U64 → Result<U64,Unit>`. Return `Err(unit)` on overflow or underflow |
| `len(xs)` | `List<A> → Nat`. Element count |
| `map(xs,&f)` | `List<A>, (A → B) → List<B>`. Apply `f` once per element, preserving order |
| `filter(xs,&p)` | `List<A>, (A → Bool) → List<A>`. Keep exactly the matching elements, preserving order and duplicates |
| `fold(xs,s,&f)` | `List<A>, S, (S,A → S) → S`. Left fold; empty input returns `s` |
| `choose(b,x,&yes,&no)` | `Bool,A,(A → B),(A → B) → B`. Invoke exactly one callback with `x` |
| `case_result(v,&yes,&no)` | `Result<A,E>,(A → B),(E → B) → B`. Pass just the payload of the selected tag |
| `iterate_while(s,&p,&step)` | `S,(S → Bool),(S → S) → S`. Test before each transition; return the first state failing the test |

All ordinary arguments are evaluated before the operation. Only callback **invocation** is conditional. Placing a write in a predecessor of `choose` executes it regardless of the choice. Place the write inside the appropriate callback to guard it.

For `fold([a₀,…,aₙ₋₁],s,f)`, let `s₀ = s` and `sᵢ₊₁ = f(sᵢ,aᵢ)` in increasing index order. Return `sₙ`. For `iterate_while`, let `s₀ = s`. On visit `i`, evaluate `p(sᵢ)` once. False returns `sᵢ`; true evaluates `step(sᵢ)` once to obtain `sᵢ₊₁`. A nonterminating predicate, transition or unbounded sequence of true decisions may diverge. Acyclic syntax is not a termination proof. Each callback invocation receives a fresh frame. No user-written back edge, mutable counter or recursive call is necessary.

The [Euclidean algorithm](examples/euclid.al) uses a record as iteration state. For `(48,18)` the states are `(48,18)`, `(18,12)`, `(12,6)`, `(6,0)`. The predicate prevents a zero divisor. The final call to the predicate does not invoke `step`. For `(0,0)` this particular algorithm returns zero.

## 5. Effects, resources and scheduling

An effect is `(mode, resource)`. A resource is a logical path resolved relative to its module unless qualified. `read` observes a snapshot without changing it, `write` may change state, and `observe` samples a source where order or consumption matters, such as a clock, random stream or queue. A consuming read is not a snapshot read. The deployment supplies a conservative may-alias relation. Absent a disjointness guarantee, assume aliasing. Runtime grants must cover the requested operations; declaring an effect never grants access.

```text
conflict(a,b) = mayAlias(a.resource,b.resource)
                and (a.mode,b.mode) != (read,read)
ordered(u,v)   = reachable(u,v,D ∪ O) or reachable(v,u,D ∪ O)
```

`orderedConflicts` requires `ordered(u,v)` for every distinct pair of co-executing nodes with any conflicting effects. Check within each body, treating a call as one interval with its full signature. Alternatives inside a single branch never co-execute. Verify again with deployment aliases before a build can run. Reject an unordered conflict even if a particular backend happens to run sequentially. A data dependency already orders two nodes. Use `after` when only completion matters, as in [the journal example](examples/order.al).

An invocation starts by checking its preconditions. A node becomes ready when every data and ordering predecessor has completed normally. A ready node runs once in that frame. `after` waits for completion, not success: `Err(e)` is a normal value. Return only after all nodes complete and postconditions hold. The result reference itself creates no short circuit.

The reference semantics admits any fair sequential topological schedule of ready nodes; calls and individual iterations run to completion before the next in that schedule. An implementation may overlap work only if its observable result and effect history are equivalent to an allowed schedule. Independent events on certified disjoint resources may commute. Neither speculative writes to an untaken branch nor a new effect after a failed barrier is permitted. Divergence and failure matter when establishing equivalence. A missing conflict is a candidate for parallelism, not proof that arbitrary reordering is safe.

## 6. Contracts, failures and evidence

`requires` clauses are conjunctions over inputs. `ensures` clauses are conjunctions over inputs and `result`, including an `Err` value. Local node IDs are not part of a contract. Each clause must type as `Bool` using literals, projections and total first-order core predicates: `eq`, comparisons, Boolean functions and `len`. These expressions may nest. No callback, external operation, partial arithmetic or recursive predicate is allowed here. A proof system may express stronger properties separately.

A false precondition stops before any body effect. A false postcondition stops after the body. A failed primitive domain check stops at that node. These are contract violations with location, not a successful `Err` branch. The invocation and its callers stop; prior external effects are not undone. Checks MUST remain active unless discharged by evidence valid for that exact contract and implementation. A host panic, missing provider or resource exhaustion is an execution or build fault, never an invented domain value. Expected failures belong in a declared result type.

For a valid input, describe an observation as `(outcome, trace)`, where outcome is `Return(v)`, `Violation(site)`, `Fault(site)` or divergence. A trace records ordered external invocations with logical arguments, outcomes and invocation paths. Divergence may have a finite or infinite trace. A backend MUST refine the allowed observations under the same input and provider assumptions. Pure means no observable effects; it does not imply termination. For a pure operation, normal results must be deterministic.

Checking a graph establishes structure, types, effect bounds and ordering under stated assumptions. It does not prove the correctness of native code, termination, an external transaction or a mathematical model. Evidence must distinguish static acceptance, executed checks, tested examples, proved properties, assumed provider behavior and backend correspondence. A proof over `Nat` cannot silently discharge a `U64` obligation.

## 7. Required rejection cases

| Change to an otherwise valid graph | Required outcome |
|---|---|
| Add an `after` edge back to a producer | Reject cycle, show the closed path |
| Reference an absent port, duplicate an ID or return `Nat` as `U64` | Reject with the offending reference or expected and actual types |
| Substitute `&publish` for a pure callback of incompatible signature | Reject signature mismatch before execution |
| Remove `write(summary)` from `alerts::run` | Reject the transitive effect via `case_result` and `publish` |
| Remove `after @before` from `order::snapshot` | Reject unordered access to `order::journal` |
| Link an implementation reading an undeclared clock | Reject the declared mismatch; an undisclosed native violation is a provider trust failure |
| Bind two resources to the same store, invalidating a disjointness assumption | Reject that deployment unless the graph orders the accesses |
| Allow an external provider to call its own logical operation through a graph | Reject the linked call cycle |

This profile intentionally stops short of floating-point semantics, infinite streams, general recursion, linear handles, a memory model for native threads and a proof language. An implementation must identify extensions rather than assigning host-specific meanings to core constructs.
