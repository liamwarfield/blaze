# Review rewinding, round 3 (2026-11-26)

Commit under review: 8ecc520 (checkpoint 46), read with `git show 8ecc520:<path>` and
`git diff b216603 8ecc520`, not from the working tree. Reviewer: read-only, no Cargo. No Bazel or
Blaze process was started: the suite unit `root-suite-5f68157` (now running the 8ecc520 suites)
was active for the whole review. Everything here is from reading the Rust against the pinned Java;
no test was run by me.

Verdict: **STOP** (blocking: IS-2, new, a one-word fix). AT-1 is fixed.

## Scope

Read: every `dict_cast` / `sequence_cast` / `sequence_noneable_cast` call site of
`blaze_packages/src/starlark_defs/{rule_class_functions,config,attr_module,aspect,util,provider}.rs`
at 8ecc520 and the nine changed lines of the diff; the diff of
`crates/blaze/tests/rewind_lost_inputs_test.rs`, `blaze_sky_exec/src/{action_execution_function,
action_execution_value,keys,skyframe_action_executor,discovery_env}.rs`,
`blaze_rules/src/cpp/{cc_compilation_context,cpp_compile_action}.rs`,
`blaze_rules/src/includescanning/{cpp_include_scanning_context_impl,legacy_include_scanner}.rs`,
`blaze_analysis/src/test/starlark_testing_module.rs`. Java: `Starlark.java:375-395`,
`Sequence.java:132-145`, `ParamDescriptor.getTypeErrorMessage`, `BuiltinFunction.java:402-409`,
`StarlarkRuleClassFunctions.java:1837`, `StarlarkAttrModule.java:456, 465`,
`ConfigGlobalLibrary.java:128`, `StarlarkTestingModule.java:60-86`, `TestingModuleApi.java`
(`analysis_test` parameters), `CcCompilationContext.java:240-262, 355-395`,
`CppCompileAction.java:600-660, 722-762, 807, 2068-2100`, `DiscoveredModulesPruner.java:50-85`,
`CppIncludeScanningContextImpl.java:92-172`, `LegacyIncludeScanner.java:628-636`,
`collect/compacthashset/CompactHashSet.java:372-440`.

Not read: `output_checker.rs` (new file, not rewinding), `rewinding_test.rs` and
`artifact_function_test.rs` (tests), `recursive_filesystem_traversal_function.rs`, the
`rewinding/` directory and `completion_function.rs` (no change in the diff), `HeaderInfo`'s
`get_transitive_collection`/`get_separate_module` ports, `NestedSet::shallow_equals` beyond its
body, `Environment::get_values_and_exceptions`.

## AT-1: FIXED

Java `Starlark.classType(Object.class)` is `"unknown"` (`Starlark.java:386-390`). At 8ecc520 every
port of a cast to `Object.class` passes `"unknown"`:

| Rust | Java |
|---|---|
| `rule_class_functions.rs:1464-1471` (`attr_values`) | `StarlarkTestingModule.java:83` `Dict.cast(.., String.class, Object.class, "attr_values")` |
| `rule_class_functions.rs:1172-1179` (initializer result) | `StarlarkRuleClassFunctions.java:1837` |
| `config.rs:346-353` (`changed_settings dict`) | `ConfigGlobalLibrary.java:128` |
| `provider.rs:469-476` (init result; was right) | `StarlarkProvider.java:302` |
| `rule_class_functions.rs:784` (`toolchains`), `attr_module.rs:579` (`values`), `:591` (`providers`), `aspect.rs:1160, 1241, 1250` | `Sequence.cast`/`noneableCast(.., Object.class, ..)` (`StarlarkAttrModule.java:456, 465`; these can never print the name) |

No `"Object"` or `"any"` literal is left in `starlark_defs`, `blaze_analysis/src/{test,starlark}`
or `blaze_cc_features` (grep). No site was wrongly changed: the casts with a real element class
keep its `classType` name (`"string"`, `"Attribute"`, `"exec_group"`, `"Subrule"`, `"Aspect"`,
`"Provider"`). (The code change is in a2b67af, checkpoint 44, not in c434f6c, which holds only
documents; that does not matter for the result.)

## Round-2 S2 items

| item | state | where (8ecc520) |
|---|---|---|
| RW-6 the test cannot tell a rewind from a build retry | FIXED | `crates/blaze/tests/rewind_lost_inputs_test.rs`: `--experimental_remote_cache_eviction_retries=0` on the rewind build and `!err.contains("retrying the build")` |
| IS-1 interrupt message dropped | FIXED | `legacy_include_scanner.rs:580-586`: `"Include scanning interrupted while {operation} {source}"` at both call sites (`processing`, `visiting`); still not printed, as Java |
| AT-2 export errors cut to the first | FIXED | `rule_class_functions.rs:1570-1575`: every error after a newline, `"Errors in exporting {name}: {errors}"` |
| S3 no shared-action rewind test | answered | new `shared_action_copies_rewound_once` (ignored by default, needs the remote worker; expectations recorded from the oracle per its header) |
| S4 order of BUILD-thread check and parameter types | FIXED | `starlark_testing_module.rs:109-139`: the `@Param` type errors first, with `getTypeErrorMessage`'s names (`string`, `function`, `dict`, `sequence`) |

The response file `2026-11-26-rewinding-response.md` has no round-2 section; the states above are
from the code.

## New findings

### S1

- **IS-2 (blocking). `computeUsedModules`: the own module is removed with the wrong order
  semantics.** Rust `crates/blaze_rules/src/cpp/cc_compilation_context.rs:335`
  `modules.shift_remove(own)` keeps the order of the remaining modules. Java
  `CcCompilationContext.java:358, 393`: `modules` is Bazel's `CompactHashSet`, whose `remove`
  moves the **last** entry into the removed slot (`CompactHashSet.java:393, 407-415` `moveEntry`),
  so the iteration order changes. Input: a compile with header modules and include scanning whose
  scan finds headers of the modules `[A, own, B, C]` (in transitive header-info order). Java's
  used modules are `[A, C, B]`; Blaze's are `[A, B, C]`. That order is the order of `topLevel`
  (`LinkedHashSet` of `usedModules`), of the `topLevelModules` nested set (the `-fmodule-file=`
  arguments of the compile) and of the discovered modules added to the inputs: a different
  command line and action key, silently. At b216603 this path stopped with `unported!`
  (`findUsedModules`); it now returns a value. Fix: `swap_remove` (IndexSet's `swap_remove` is
  exactly `moveEntry`). `compute_top_level_modules` (`cpp_compile_action.rs:1177`) is right to use
  `shift_remove`: Java's set there is a `LinkedHashSet`. Not probed (no header-module toolchain in
  the corpus; suite running).

### S2

- **IS-3. A failed Skyframe read in discovery is folded into "values missing".**
  `blaze_sky_exec/src/discovery_env.rs` `get_tree_artifact_values` and `get_discovered_modules`
  use `get_values_and_exceptions(..).ok()?`: whatever error that call returns (an interrupt, by its
  Java signature) becomes `None`, a restart, where Java throws `InterruptedException` out of
  `discoverInputs`. Masked: the evaluator sees the interrupt elsewhere. Fix: carry the error.

### S3

- Header modules with scanning and tree artifacts among sources/headers are now ported (were
  `unported!`); no test or oracle case for them was shown. `DiscoveredModulesPruner` is fixed to
  `DEFAULT` (declared). `/showIncludes`, grep-includes, include hints, swig stay marked.
- `RewindingTest` cases and the two end-to-end tests stay `#[ignore]` by default.

### S4

- `starlark_testing_module.rs:120-123`: `is_sequence` accepts list and tuple; a Java `Sequence`
  is also a `range`.

## Skim of the rest (faithful by reading)

- `expand_tree_artifacts` and `handle_tree_artifacts` follow Java's order (children appended in
  place of each tree; one all-or-nothing read). `find_minimal_set_of_required_modules`,
  `compute_top_level_modules`, the tail of `discover_inputs` (`usedModules` kept across a restart,
  `discoveredModules` only for a non-C++20 `.pcm` output) and
  `ActionExecutionValue::with_discovered_modules` (Java `create`'s three argument checks,
  `ModuleDiscovering`) match the Java lines above. `values_equal` now also compares the discovered
  modules with `shallowEquals`.
- `discovery_env.rs` lends the node's environment through a scoped thread-local slot (declared
  PORT); discovery runs synchronously on the function's thread. Rewinding paths
  (`skyframe_action_executor.rs` lost-input handling) are unchanged apart from taking the
  environment instead of its listener.

## Verdict

**STOP**, bound to 8ecc520. Blocking: IS-2 (`cc_compilation_context.rs:335`: `shift_remove` where
Java's `CompactHashSet.remove` moves the last entry into the hole, so the used-module order, and
with it the compile's module arguments, differs). AT-1 is fixed; nothing else blocks.

# Round 4 (at 9266a37)

Reviewer: read-only, no Cargo, nothing run (the suite was active while this part was read). Read
from `git show 9266a37:<path>`: `cc_compilation_context.rs` (`compute_used_modules`, its test,
`handle_tree_artifacts`), `cpp_compile_action.rs` (the four `discovery_interrupted` sites,
`find_used_modules`, `compute_transitively_used_modules`, `compute_top_level_modules`),
`discovery_env.rs`, `evaluator.rs` (`dirty_rewind_graph_and_reset_entry`, `register_done_deps`,
`eval_undone_dep`, `eval_dep`, `wait_for`, `find_cycle`, `compute_claimed`, the head of
`eval_keys`), `in_memory_graph.rs` (`create_if_absent*`), the `environment.rs` and
`completion_function.rs` diffs, `lost_important_output_handler_module.rs`. Java at the pin:
`CcCompilationContext.java:236-397`, `CompactHashSet.java:372-440`, `CppCompileAction.java:575-612,
2074-2101`, `AbstractParallelEvaluator.java:868-921, 1020-1140`, `InMemoryGraphImpl.java:155-207`,
`IncrementalInMemoryNodeEntry.java:284-333`, `SkyFunctionEnvironment.java:234-262`,
`CompletionFunction.java:385-420`, `LostImportantOutputHandlerModule.java`,
`NotifyingHelper.java:60-135`.

All five items named in the task are in the commit (`git diff 8ecc520 9266a37`): none is left
for the next checkpoint.

## Round-3 items

| item | state | evidence |
|---|---|---|
| IS-2 (S1) | FIXED | `cc_compilation_context.rs:338` `modules.swap_remove(own)`; `IndexSet::swap_remove` is `moveEntry` (`CompactHashSet.java:407-417`: last entry into the hole; iteration is by entry index). An absent own module is a no-op on both sides. |
| IS-2 test | from Java | `compute_used_modules_removes_own_module_as_compact_hash_set`: insertion order [a, own, b, c] follows the Java loop (main module, then separate module, of each transitive header info); [a, c, b] is `moveEntry` applied by hand. Not taken from Blaze. Not run by me. |
| IS-2, other readers of the order | none wrong | One caller, `find_used_modules` (`cpp_compile_action.rs:1752`). The order flows to `used_modules` -> `compute_transitively_used_modules` (keys in that order) and `compute_top_level_modules` (`LinkedHashSet` in Java, `shift_remove` here: right). |
| IS-3 (S2) | FIXED | `discovery_env.rs:79,109` return `Err(ExecException::Interrupted)`; the four sites (`cpp_compile_action.rs:1876, 1928, 2497, 2538`) turn it into an `ActionExecutionException` with `interrupted` set, and `skyframe_action_executor.rs:2771` turns that into `ExecutionFailure::Interrupted`, unreported: the effect of Java's `InterruptedException` leaving `discoverInputs`. Missing values stay `Ok(None)` (restart), as `env.valuesMissing()` / a null value. |

## New findings

### S1

- **EV-1 (blocking). `register_done_deps`: the new claim can leave a node owned and never
  computed (a hang) when a node finds two or more undone deps.** `evaluator.rs:2575-2584` sets
  `dep_state.owner = this thread` for every dep that answered `NEEDS_SCHEDULING`, for the whole
  loop; the deps are evaluated only afterwards, one after another (`:2655-2659`,
  `eval_undone_dep`). A claimed dep is not on its owner's stack until `compute_claimed` runs
  (`:1820-1826`), and `find_cycle` sees only keys on a stack (`owner_and_index`, `:3484-3488`,
  `position(..)?`); `wait_for_outcome` (`in_memory_graph.rs:234`) has no timeout. Two cases:
  (a) deps `[D1, D3]` both claimed, D1 depends on D3: this thread computes D1 inline, D1 requests
  D3, `eval_dep` gets `ALREADY_EVALUATING` with `owner == this thread` (`:1741-1763`, no case for
  its own claim), `wait_for` finds no cycle and the thread waits for itself. (b) deps
  `[D2, D1]`, D2 `ALREADY_EVALUATING` on thread U, D1 claimed: this thread waits for D2 first; U
  requests D1, sees an owner, waits; neither wait is seen as a cycle. Java
  (`AbstractParallelEvaluator.java:1127-1138`): `enqueueEvaluation(depKey)` for each such dep at
  once, on the pool; nothing waits. Input: any rewind whose graph dirties two nodes that a
  third, still-running node has read as done, one below the other (two `ArtifactNestedSetKey`s
  `S1 ⊃ S2` of another action's inputs, or a nested-set key and the action below it) and that
  node finishes before the rewinding action's thread re-requests them. Before this change the
  same window stopped with `check_state!` ("node in flight from an earlier evaluation"); it now
  hangs in these two cases, and the single-dep case the change aimed at is right. So the answer
  to the task's question: the claim does not change which thread evaluates the dep (the thread
  that got `NEEDS_SCHEDULING` always did) nor any listener event (it emits none, and
  `enqueue_evaluation` stays in `eval_undone_dep`), but it adds a wait that Java does not have.
  By reading; not reproduced (no Cargo, no test of two undone deps exists). Expected: one of
  (1) `eval_dep`/`eval_undone_dep` on `ALREADY_EVALUATING` with `owner == me` and the key not on
  this thread's stack computes it now; plus `NEEDS_SCHEDULING` deps evaluated before the
  `ALREADY_EVALUATING` ones are waited for; or (2) each claimed dep handed to a fresh thread at
  the claim (Java's enqueue); with a test of both cases.

### S2

- None new. (`compute_transitively_used_modules` runs the `Non-module?` check after the read
  instead of per module before `get`: only the order of two failures that cannot both be seen.)

### S3

- `RewindingTest` (`rewinding_test.rs`: 19 `#[ignore]`) and the IS-2 unit test were not run by
  this role; the response says IS-2/IS-3 were "not compiled yet" when written. Test counts for
  them at 9266a37 are owed by the implementer.

### S4

- `in_memory_graph.rs:340`: `create_if_absent` and `create_if_absent_unnotified` carry the same
  Java marker (line 217).

## Faithful by reading

- **Rewind `getBatch`** (`evaluator.rs:2093-2146`): GET_BATCH(REWINDING) for every child first
  (`NotifyingHelper.java:106-110`), then every missing child created without a CREATE_IF_ABSENT
  event (`InMemoryGraphImpl.java:157-169`: the graph calls its own `createIfAbsentBatch`), then
  `markDirty(REWIND)` per child in post-order with the notifying entry's two events and
  `dirtied` only on a non-null result; a new entry is not done, so `markDirty(REWIND)` is a
  no-op (`IncrementalInMemoryNodeEntry.java:328-332`). Order of events equals Java's. The
  creation happens on the rewinding thread only; no other thread's evaluation changes.
- **GET_BATCH(PREFETCH)** (`environment.rs:207-221`): test listener only, every previously
  requested dep (`prefetchDeps` of the in-memory graph excludes none).
- **Completion function** (`completion_function.rs:857-923, 1343`): the handler's metadata
  provider is the full input map only when `requiresHiddenOutputMetadata()`, else the important
  inputs (`CompletionFunction.java:402-407`).
- **`LostImportantOutputHandlerModule`**: multiset `removeExactly(.., 1)`, `expand` (tree
  children, archived artifact, fileset link targets), registration only when enabled,
  `requiresHiddenOutputMetadata` false (the interface default). Test module only.

## Not read

`rewinding_test.rs` (2,870 lines), `skyframe_action_executor.rs`'s 357-line diff apart from
the two interrupt sites, `graph_listener.rs`, `dump.rs`, the body of `eval_keys` after its
cycle pre-check, `ActionRewindStrategy` (its diff is visibility and line markers only).

## Verdict

**STOP**, bound to 9266a37. Blocking: EV-1 (`evaluator.rs:2575-2584`: the claim made in
`register_done_deps` for every `NEEDS_SCHEDULING` dep is held while other deps are waited for
or computed, and a claimed key that is not on a stack is invisible to the cycle check, so two
undone deps of one node can hang the build where Java enqueues both). IS-2 and IS-3 are fixed.

# Round 5 (at ebfc600)

Date 2026-12-03. Reviewer (Fable 5.2): read-only, no Cargo, no test run, no evaluator probe.
Read at `ebfc600` (the tree's `evaluator.rs` equalled the commit while I read it; three comment
lines were added to the tree afterwards): the whole of
`git diff 9266a37 ebfc600 -- crates/blaze_skyframe/src/evaluator.rs` and of
`in_memory_graph.rs`; `evaluator.rs` `eval_dep` (:1715-1873), `compute_on_fresh_thread`,
`compute_claimed`, `compute_claimed_now` (:1889-1997), `evaluate_node`, `evaluate_node_once`
(:2018-2157), `dirty_rewind_graph_and_reset_entry` (:2198-2279), `register_pending_deps`,
`register_done_deps`, `take_unstarted_claim`, `eval_undone_dep` (:2635-2870), `wait_for`,
`find_cycle` (:3606-3697); `in_memory_graph.rs` `NodeState`, `Node` (:141-250). Java at the pin:
`AbstractParallelEvaluator.java:960-1140`.

**Verdict: STOP at `ebfc600`.** Blocking: EV-2. EV-1 itself is closed.

## EV-1: closed

| question | answer |
|---|---|
| self-wait, cross-wait | Gone. Both callers of `wait_for` take an unstarted claim first (`eval_dep` :1836, `eval_undone_dep` :2833 and :2844). A thread waits only for a node whose owner is running `compute_claimed` for it or has published an outcome. |
| (a) a claim left unstarted | Not without a panic. Between the claim (:2708-2711) and the loop of `eval_undone_dep` (:2786) nothing returns early; `eval_undone_dep` does not unwind for an error, a cycle, an abort or an interrupt of an earlier undone dep (`compute_claimed_now` turns each into an outcome). Under `--nokeep_going` or an interrupt every later claim is still taken, noted in flight (`enqueue_evaluation`, `enqueue_after_error` when aborting) and published as `Aborted`/`Interrupted`, so its waiters wake. A panic in between (the inconsistency receiver, a `check_state!`) leaves the flag set; that is a crash of the build. A rewind of a claimed node meanwhile is a no-op (`markDirty(REWIND)` on a node that is not done). See EV-2 for a rewind after the claim was taken. |
| (b) lock order | `take_unstarted_claim` runs under the node's lock and takes no other lock; its callers hold only that lock (`eval_dep` :1763, `eval_undone_dep` :2827; `register_done_deps` holds none when it calls). The wait graph's lock is taken before a node's (`compute_claimed` :1930-1932, `find_cycle` :3660), never after it (`wait_for` drops it at :3624 before :3625). No inversion. |
| (c) cycles | Between the take and `compute_claimed`'s push the key has an owner and no stack index, exactly as a key claimed by `eval_dep`'s `NEEDS_SCHEDULING` branch always had: a waiter arriving in that window records its wait and sees no cycle, and the edge that closes a cycle is a wait made by the key's own computation, after the push, whose `find_cycle` then sees every earlier wait. A claimed dep that depends on its claimer (`top` claims `b`, `b` requests `top`): `b` is on the claiming thread's stack above `top`, `eval_dep(top)` answers `ALREADY_EVALUATING` with that thread as owner, `find_cycle` returns true, `b` gets `InCycle` and `top`'s `cycle_rdeps` gets `b`; no wait, no second evaluation. By reading; no test covers it, and I did not read the cycle detector that reports it afterwards. |
| (d) two evaluations | No. The entry answers `NEEDS_SCHEDULING` once per dirty-to-evaluating transition, the flag is set only there and cleared under the node's lock by the one successful take; the registering thread's own `NEEDS_SCHEDULING` arm evaluates only if its take succeeds. |
| (e) events, order | The fix adds no listener event. `progress().enqueueing(dep)` moved with the claim: Java calls it at the registration (`AbstractParallelEvaluator.java:1130`), Blaze when the dep is started by whoever takes it, and as `enqueueAfterError` if an earlier undone dep failed under `--nokeep_going` in between. Timing of a progress call only; S4. The order of `ADD_REVERSE_DEP`/`SIGNAL` events in `register_done_deps` is unchanged by this diff and was not re-read. |
| the diff | Nothing lost or duplicated in the EV-1 code. The diff also holds work of other threads, which I read but did not review against Java: the stall gate (`stall_gate` field, `root_queue`, `drain_root_queue`, `stall_until_go_ahead`, `compute_claimed` split into `compute_claimed_now`; Skymeld), `get_lifecycle_state_for_testing`, and the `server_logger::warning` at :3038-3048. The split of `compute_claimed` keeps `drop(job)`, the stack pop and `publish_outcome` once, in the old order. |

## New finding

### S1

- **EV-2 (blocking). `eval_undone_dep` acts on an answer that can be out of date and then
  fails the build.** `register_done_deps` records each undone dep's answer in its loop (:2726)
  and uses it later, one dep after the other (:2786-2788), each possibly after a long inline
  evaluation of an earlier one. For a `NEEDS_SCHEDULING` dep whose claim another thread took,
  the second arm (:2843-2866) expects an outcome or an owner. Neither is there when the taker
  finished the dep (`publish_outcome`: outcome set, owner cleared) and the dep was rewound
  again before this thread arrives: `dirty_rewind_graph_and_reset_entry` calls
  `refresh_snapshot` (:2260), which clears the outcome of a node that is not done
  (`in_memory_graph.rs:193`), and nobody owns it until the rewinding action requests it again.
  Then `check_state!(state.owner.is_some(), "node in flight from an earlier evaluation")`
  (:2859) panics and the build crashes. Input: `top` registers `[a, b]`, both rewound; while
  this thread evaluates `a`, the action that rewound `b` takes `b`'s claim and finishes it; a
  second consumer of the same lost output (the usual case when a remote output is evicted)
  rewinds `b` again; this thread reaches `b` before that consumer's restart requests it. Java
  has no such state: it enqueued `b` at the registration and consults nothing later
  (`AbstractParallelEvaluator.java:1127-1131`). Before this fix the registering thread kept a
  `NEEDS_SCHEDULING` claim until it evaluated the dep itself, so the dep could not finish and be
  rewound under it: the fix opened this path. The `ALREADY_EVALUATING` arm had the same hole
  before (a dep that another thread was evaluating at the registration, finished and rewound
  again); earlier rounds did not flag it. By reading; not reproduced.
  Expected: when the dep has no claim to take, no outcome and no owner, it finished and was
  dirtied since the answer; return without waiting (the requester has `restart_requested`, and
  its next run requests the dep through `eval_dep`, which registers anew). A test: `top`
  registers `[a, b]`; a second thread takes and finishes `b`; `b` is rewound again while `a` is
  still being evaluated.

### S3

- No test for the cycle of row (c), and none where a taker finishes the dep before the
  registering thread reaches it. The three EV-1 tests (30 runs each, 30 s timeout) were not run
  by me.

## Not read

`rewinding_evaluator_test.rs` beyond its test names and helpers, `stall_gate.rs` and its test,
`invalidation.rs`, `lib.rs`, `simple_cycle_detector.rs`, `rewinding_test.rs`.
