# Working with AgentLang

> [0.2 extension: Inspect a query, its execution boundary and its caller](../v0.2/text.md). This document remains the 0.1 baseline.

**Draft 0.1 | Human workflow and review guide**

Start with a concrete outcome and a boundary the agent may not cross. Review the algorithm as a flowchart, follow an individual value when something looks wrong, and approve one exact change. The same work can be done from a text view. This describes the intended workspace, not commands or features of a released editor.

## 1. Give the agent an observable task

> Read a batch of sensor readings. Count readings strictly above 10, including duplicates. Save the count once. If the source is unavailable, leave the summary alone. If the write outcome is unknown, tell me and do not retry.

Before accepting a graph, settle the cases that change behavior. Is a reading of exactly 10 high? No. Is an empty batch the same as a missing batch? No: an empty batch writes zero; a missing batch must not write. These answers become acceptance cases, not just comments in a prompt.

| Input or provider response | Expected value sent to the writer | Expected outcome |
|---|---|---|
| `[9,10,11,11]` | `2` once | `Ok(unit)` if confirmed |
| `[10]` | `0` once | `Ok(unit)` if confirmed |
| `[]` | `0` once | `Ok(unit)` if confirmed |
| `Err(Unavailable)` on read | No call | `Err(Unavailable)` |
| `[11]`, writer rejects | `1` once | `Err(Rejected)` |
| `[11]`, confirmation lost | `1` once, no retry | `Err(UnknownOutcome)` |

Grant the agent permission to edit the implementation in a draft. Keep the accepted requirements, public contract, allowed effects, test expectations and provider trust policy separately protected. Permission to edit a node is not permission to execute its live effects. A new requirement may change the contract, but it needs its own visible decision.

## 2. Read the algorithm in two views

Open [alerts.al](examples/alerts.al) at `alerts::run`. Start with the control view. This view expands the two callbacks of `@report`. The decision is the tag of `@batch`, not whether the list is empty.

```text
                    Start
                      |
             run/@batch: load
                      |
           run/@report: which tag?
                /             \
             Ok(xs)         Err(reason)
               |                 |
        publish/@count     propagate/@failure
               |                 |
        publish/@saved           |
               |                 |
        return save result   return Err(reason)
```

Check the paths first. Can a read failure reach the writer? No. Can a failed write re-enter the writer? No. Is there a path for an empty but successful batch? Yes, through `publish`. A control view must not draw an arbitrary sequence between independent operations or hide an effect inside a collapsed block. When collapsed, show effect and failure summaries.

Switch to the data view, select the writer's `count` port and follow its producers. Here is the success path expanded with expected values for the first acceptance case:

```text
run/@batch      Ok([9,10,11,11])
                         | Ok payload
publish/xs          [9,10,11,11]
                         |
count_high/@kept      filter  <---- high/@above: x > 10
                         |
                      [11,11]
                         |
count_high/@count       len
                         |
publish/@count           2
                         |
publish/@saved         save(2)
```

The values illustrate a worked example, not a recorded run. `publish/@count` and `count_high/@count` are distinct nodes in different functions. The control view shows why the write occurs; the data view shows why the argument is two. Both selections address the same snapshot, function and node. A port, callback or completion dependency can be inspected without exposing native library internals.

In the text view a person can change the graph directly. A block edit and a text edit both produce a proposed graph transaction. Moving a block, changing its display label or folding a region only changes the presentation. In an accessible outline, each node must also expose its name, inputs, output, branches, effects and ordering predecessors without relying on color or spatial position.

## 3. Inspect iteration without drawing a back edge

Open [euclid.al](examples/euclid.al). The static diagram has one `iterate_while` node with a condition and a transition. Expand the node by invocation, not by copying the body into the source. For `gcd(48,18)` the expected table is:

| Visit | State before test | `active` | Next state |
|---|---|---|---|
| 0 | `(48,18)` | true | `(18,12)` |
| 1 | `(18,12)` | true | `(12,6)` |
| 2 | `(12,6)` | true | `(6,0)` |
| 3 | `(6,0)` | false | No step; return `6` |

Select visit 2 to see the values at `step/@r`. Visit 3 has no such value. An absent execution is different from a computed zero. The same distinction applies to a branch that was not taken. A run view may show repeated visits even though the static source is acyclic.

## 4. Ask for a change and review the consequences

Select `alerts::high/@above` on the baseline snapshot and request: “Include readings equal to 10 as well. Do not change the source, writer, error behavior or number of calls.” The agent should return a proposal, not overwrite the accepted snapshot.

```diff
-    ensures core::eq(result, core::gt(x, 10u64));
+    ensures core::eq(result, core::ge(x, 10u64));
-    @above: Bool = core::gt(x, 10u64);
+    @above: Bool = core::ge(x, 10u64);
```

The first pair changes a guarantee. The second changes its implementation. With implementation-only permission, the agent must request a contract decision. Changing only the implementation violates the old postcondition at `x = 10`. If the requirement change is approved, review both edits and the corresponding acceptance cases together.

| Review item | Expected impact |
|---|---|
| Affected functions | `high → count_high → publish → run`, following callers |
| `[9,10,11,11]` | Count changes from 2 to 3 |
| `[10]` | Count changes from 0 to 1 |
| Empty, failed read and failed write cases above | Unchanged |
| Resource access, permissions, providers | No change requested |
| Evidence | Recheck the changed contract, affected callers and relevant acceptance cases |

A useful review also shows what did **not** change. Reject an unrelated provider switch, weakened error handling or a hidden retry even when the new counts are correct. If the requirement is rejected, discard the whole proposal. If someone changed the base meanwhile, compare against the new base and rerun checks. Never retarget a stale node ID by its screen position.

## 5. Check the build separately

Review the [provider choices](providers.md) for the selected deployment. A Rust reader and a Go writer may serve the same graph. Ask where the readings go, which resources are writable, what transports cross process boundaries, and why each provider satisfies the contract. An unsupported target should produce a missing-binding report, not a rewrite of the algorithm.

The agent may recommend a compatible set. A change of adapter, trusted evidence, destination or runtime should be visible even if the source diff is empty. Compare the proposed lock with the accepted lock and freeze the selected artifacts before running acceptance checks. For an all-AgentLang alternative, inspect [peak.al](examples/peak.al) and compare a native `larger` provider with `local_larger`. The caller stays unchanged.

## 6. Run, investigate and accept

Start with controlled inputs and a recording test writer. Compare **both** the returned value and the ordered external calls with the acceptance table. A run returning `Err(Unavailable)` after writing zero is wrong even though the final error matches. Label simulated, recorded and live events distinctly. Real writes require explicit deployment authorization.

When a result differs, select the first wrong value and walk upstream. If the count is wrong, inspect the retained list, then the predicate result for each reading. If there was a write on a failed read, inspect the branch and whether the write was computed before the branch. Waiting with `after` cannot replace a success check. [order.al](examples/order.al) illustrates a case where waiting alone is intentional.

For replay, identify an event by graph and build revisions, call path, local node, iteration and occurrence, logical operation and matching input. Reuse a recorded answer only under an explicit compatible replay mapping. A changed writer argument from `2` to `3` is a mismatch: stop or use an approved test double. Never fall through to a live write. Mark redacted or missing data as unavailable. Recompute pure descendants only when their inputs and dependencies permit it. Recording a response does not reproduce an external world or undo a write.

Before acceptance, separate static checks, example runs, proved claims and trusted assumptions. Publish the reviewed graph, approved requirements, evidence references and build lock as one project snapshot only if its base is still current. This publication is distinct from deployment. A failed check leaves the accepted snapshot intact. Restoring an earlier snapshot restores the algorithm and selection; it does not reverse effects that already happened.
