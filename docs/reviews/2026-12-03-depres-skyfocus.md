# Review: dependency resolution on the state-machine driver; Skyfocus (first reviews)

Reviewer (Fable 5.2, read-only), 2026-12-03. Commit read: `2a0c6b0` (code commit `352f1fb`); the
files read are unchanged in the working tree against that commit (`git diff --stat 2a0c6b0`
empty for them). Binary: `~/.cache/blaze/work/root-runs/blaze-2a0c6b0`. Oracle:
`bazel-9.3.2-linux-x86_64`. Java paths are relative to
`src/main/java/com/google/devtools/build/`.

| Part | Verdict at `2a0c6b0` | Blocking |
|---|---|---|
| 1. Dependency resolution on the state-machine driver | **STOP** | P1-1 |
| 2. Skyfocus | **STOP** | P2-1 |

Both parts are close: in each, one behaviour blocks and the rest of the port reads line by line
as the Java. No dependency edge is lost or added, and no stale build was found.

## Scope

Read against the Java, in full:

- `crates/blaze_skyframe/src/state.rs` (Driver, TaskTreeNode, Lookup, producers,
  EnvironmentForUtilities) against `skyframe/state/Driver.java`, `TaskTreeNode.java`,
  `Lookup.java`; the request paths of `environment.rs` (:410-793, :985-1020) against
  `skyframe/SkyFunctionEnvironment.java:486-625`.
- `producers/dependency_map_producer.rs` (DependencyMapProducer, DependencyProducer with
  ExecGroupErrorEmitter and materializer targets, PrerequisitesProducer),
  `transition_applier.rs`, `configured_target_and_data_producer.rs`,
  `configured_aspect_producer.rs`, `blaze_build_config/src/build_configuration_key_producer.rs`
  (key map producer, key producer, PlatformProducer), `skyframe.rs:520-600`, and the caller
  `dependency_resolver.rs:894-1012`, against the Java classes of the same names and
  `lib/skyframe/DependencyResolver.java:340-475, 660-810`.
- `crates/blaze_sky_top/src/skyfocus.rs:105-860` against `lib/skyframe/SkyframeFocuser.java`,
  `SkyfocusExecutor.java`, `SkyframeExecutor.java:1175-1190, 4121-4226, 4628-4690`,
  `runtime/CommandEnvironment.java:963-985`, `analysis/BuildView.java:278-320`,
  `buildtool/BuildTool.java:423-435`; the hooks in `dispatcher.rs:1057-1090`,
  `commands/build.rs:1061-1088`, `incremental.rs:1448-1482`, `skyframe_executor.rs:816-830`.

Not read: `dependency_resolution_helpers.rs`, `errors.rs`, `config_conditions_producer.rs`,
`dependency_context_producer.rs`, `target_and_configuration_producer.rs` (the next conversion),
the rest of `blaze_build_config/src/skyframe.rs`, the evaluator's changes in this commit except
its exception path (`evaluator.rs:3380-3470`), `in_memory_graph.rs`, the globs driver; for
Skyfocus the bodies of `skyfocus_support.rs`, `dump_skyfocus_keys`,
`get_sky_function_name_count`, the hooks in `dump.rs`, `query.rs` and `build_view.rs` (located,
not read line by line), the option converters. No test was run (no Cargo); the test counts are
the implementers'.

Probes (one workspace, one output root per side, one server at a time, `--jobs=4`, in the gap
between root's suite runs; driver scripts, workspace template and all step outputs in
`~/.cache/blaze/work/review-depres-skyfocus/`, `out-oracle/` and `out-blaze/`; the output roots
are deleted). The workspace has a select on a `config_setting` with `flag_values`, an attribute
with a Starlark transition, a split transition, an exec and a `config.none()` attribute, an
aspect on a label list holding an alias, a toolchain, and a platform given by `--platforms`.

## Part 1: dependency resolution

### What holds

- The driver is Java's: one global FIFO ready queue, `enqueue` and `lookUp` counted as pending
  children, one grouped request per pass of the loop in the order the lookups were added (the
  unary request for one), results delivered in that order, the parent re-queued at the end of
  the queue when its last child finishes, an unhandled exception left pending and the machine
  not done. The producers match state by state, including the extra task node of
  `PlatformProducer` under `BuildConfigurationKeyProducer` (its `runAfter` is DONE) and the
  "first accepted wins on a tie" rule of `emitErrorIfMostImportant`.
- Every key a Java producer requests is requested (PLATFORM, PLATFORM_MAPPING,
  BUILD_OPTIONS_SCOPE, BASELINE_CONFIGURATION, STARLARK_BUILD_SETTINGS_DETAILS, the configured
  target, its BUILD_CONFIGURATION, PACKAGE when the transitive state lacks it,
  LOAD_EXEC_ASPECTS, the aspect keys), and each request registers the dep
  (`environment.rs:617-709`). Measured: in `dump --skyframe=deps`, of 510 analysis nodes after a
  warm build 497 have identical groups and 13 the same keys in another order; after a platform
  edit 500 of 501 and 1; no node has a key the other side lacks.
- Incremental builds in one server equal the oracle in 8 of 8 steps (content of the top
  target's output, and the "packages loaded, targets configured" counts): cold; after an edit
  of a dependency's BUILD file; of the `config_setting`'s flag value; of the transition's .bzl;
  of the toolchain's target; of the platform's constraint; after adding `flags` to the
  platform; after changing them.
- **The implementer's open finding is explained, and it is not a second problem.** The
  "all-done" recording was not all-done on the oracle's side: the oracle's second `cquery` after
  a cold start analyses everything again (its log: `83 packages loaded, 451 targets
  configured`, then `82 packages loaded, 451 targets configured`; Blaze: `0 packages loaded`),
  so the oracle's groups there were cold groups. With a third command, where the oracle reports
  `0 packages loaded, 2 targets configured`, the first evaluation of a copy of each node has
  identical groups on both sides (`//top:t1b`, `//top:top2` by `cquery`; `//top:t1c`,
  `//top:top3` by `build --nobuild`). The reading that explains every recorded difference is
  the first one root listed: in Java a value that is done completes in the same pass and a
  value that is not done stays pending across the restart (`Driver.java:83-111`). For
  `//toppkg:t1`: PLATFORM(host), the `config.none()` target and the toolchain target were not
  done at the first request, the target-configuration chain ran on previously requested keys to
  its configured-target lookup in the same pass (one round "early"), and the others continued
  only after the restart (one round "late").

### Findings

**P1-1 (S1, blocking). The driver treats every looked-up value as done; where Java's first pass
ends with a pending lookup and the function throws, Blaze goes on and prints more.**
`state.rs:13-17, 443-501`; `environment.rs:676-708` (a request waits for values that are not
done); Java `skyframe/state/Driver.java:83-111`, `lib/skyframe/DependencyResolver.java:729-752`
(the accepted error is thrown right after a `drive` that returned false).

- Input: `two_errors(name = "two", a_dep = ":leaf", b_dep = ":leaf")`, `a_dep` with a Starlark
  transition that reads a Starlark flag and fails, `b_dep` with one that reads a native option
  and fails (`tmpl/de`). `build --nobuild //de:two`, with and without `-k`, first request of the
  flag's details in the server. Oracle, 5 of 5 runs: one traceback (B) and the edge error.
  Blaze, 5 of 5: B's traceback, then A's traceback, then the edge error. (Checkpoint 53 printed
  A then B: this commit fixed the choice and the order, the second traceback is what is left.)
  In Java the lookup of the flag's details is pending when B's error is accepted, so A's
  transition is never applied.
- Same cause, not blocking alone (S2): the groups of `dump --skyframe=deps` differ from the
  oracle's on a cold build (2 of 35 main-repository nodes) and after an ordinary edit (the
  re-evaluated node, from the first group after the changed one: the dirty dependencies are not
  done when Java requests them again), keys equal; 9 of 21 `StateMachineTest` cases are ignored
  for it (`state_machine_test.rs:280, 285, 385, 390, 475, 527, 549, 574`, and :757 for another
  reason).
- Ruling R2-3 (2026-11-18) accepted an order-only deviation in one cquery tie-break; an extra
  error block is outside it.
- Fix expected: the request of a pass delivers only the values that are done when it is made
  and keeps the rest pending; `drive` returns false with them pending; the function's code after
  the drive runs (as Java's first pass does), and only then are the pending values waited for
  and the driver resumed. That reproduces Java's groups as well and lets the ignored cases run.

**P1-2 (S1, not introduced by this commit; cause not located). Without `-k`, Blaze sometimes
reports the own errors of two failed dependencies in one build.** Oracle: never, in 27 runs
without `-k` (at most one dependency's own error, sometimes with the parent's "referenced by"
line for another). Blaze `2a0c6b0`: 7 of the same 27 (`//de2:badtwo` with two failing
rules: both analysis failures; `//de2:nopkg`: the missing package, the failing rule and the
"referenced by" line; `//de3:m3` on its first build). Checkpoint 53 (`5611029`): 3 of 12, so
the conversion did not cause it. The evaluator drops a second error as Java does
(`evaluator.rs:3388-3440`), so the second report comes from elsewhere; I did not find where.
Which single error the oracle reports in these cases varies with timing (5 variants, 2 runs
each), so only the count is a finding. To the evaluator or analysis owner; run again with the
re-check of P1-1.

**P1-3 (S4).** `environment.rs:78-87` still says the state-machine library is skipped and that
no Blaze function drives a state machine. `BuildConfigurationKeyValueKey::create_for_producer`
(`build_configuration_key.rs:87`) has no caller left.

Observation for root, outside this review: which command re-analyses differs. The oracle's
second identical `cquery` after a cold start analyses everything again and Blaze's does not
(above); in the sequence `build --nobuild //top:top`, `build --nobuild //de:two` (fails),
`build --nobuild //de2:missing`, Blaze `2a0c6b0` reports `75 packages loaded, 423 targets
configured` for the third command where the oracle and checkpoint 53 report `1 packages loaded,
0 targets configured` (`out-*/fail/n2r1.stderr`). Not explained here.

## Part 2: Skyfocus

### What holds

- The focus algorithm is Java's: leafs are BUILD_ID and the active directories' FILE_STATE
  keys, roots the remembered top-level evaluations; kept are the reverse-dependency closure of
  the leafs, the direct deps of those nodes (with the artifacts of a nested-set key) and the
  roots; the verification set is the FILE_STATE and DIRECTORY_LISTING_STATE keys below the kept
  deps, minus the kept deps; kept deps lose their direct deps and the reverse deps outside the
  closure; verification-set nodes lose all reverse deps; undone nodes stay; the rest is removed
  with its action-cache entries.
- Measured in one server on both sides, 23 steps: return codes equal in 22, messages equal in
  22, output content equal in 13 of 14. Equal: "Focusing on 14 roots, 6 leafs"; the frontier
  dump as a set (989 keys); an edit inside the active directories; `query` and `cquery` refused
  with exit 2; an edit outside with exit 2 and Java's text; a configuration change refused
  under `strict` and rebuilt under `warn`; a second top-level target outside the focus, then an
  edit inside and a rebuild of the first; an edit of the second target's source (exit 2);
  `clean`; derived active directories (dump, edit inside, edit outside); the clean build at the
  end.
- At the pin `--experimental_frontier_violation_check=warn` does not soften a file change
  outside the active directories (`SkyframeExecutor.java:4170-4226` throws in both modes; the
  oracle exits 2). It only matters for a configuration change. Blaze has the same shape.

### Findings

**P2-1 (S1, blocking). After a frontier violation the next build succeeds; the oracle keeps
refusing until `clean`.** `skyframe_executor.rs:825-828` (the violation path drops the
evaluator and returns the error), `incremental.rs:1448-1482`; Java
`lib/skyframe/SkyframeExecutor.java:4136-4138, 4170-4226` (the exception leaves the evaluator
and `skyfocusState` as they were, nothing is invalidated, so the next command finds the same
difference).

- Sequence (`run-sf2.sh`, flags `--experimental_enable_skyfocus
  --experimental_active_directories=top,top/BUILD.bazel,top/in.txt`): build `//top:top`; append a
  line to `pkg/x.txt`; build three times; append to `top/in.txt`; build.
  Oracle: exit 0, then 2, 2, 2, 2. Blaze: exit 0, 2, then 0 with `83 packages loaded, 450
  targets configured` (an empty graph) and no "Focusing" line, then 0, 0. Blaze's outputs are
  correct for the edited sources, so this is not a stale build; it is a refusal that holds for
  one command only, and afterwards the state still says "focused" (a later edit outside is
  refused once more) over a graph on which no focusing ran.
- Fix expected: the violation leaves the kept graph and the Skyfocus state as before the
  command, so the next command reports the same paths and exits 2; the sequence above goes into
  the integration test.

**P2-2 (S2).** `dump --skyframe=active_directories` with user-defined directories prints
another order: oracle `[MODULE.bazel.lock, <output base>/MODULE.bazel.lock, top/BUILD.bazel,
top/in.txt, top]`, Blaze `[MODULE.bazel.lock, top/BUILD.bazel, top, top/in.txt, <output
base>/MODULE.bazel.lock]` (`skyfocus.rs:559 concurrent_hash_set_order`; Java
`SkyfocusExecutor.java:233`). The output base path differed between my sides, which can move
that one key; `top` and `top/in.txt` are swapped regardless. With derived directories the order
is equal.

**P2-3 (S2, not shown different).** The derivation asks `get_build_file_for_package`
(`skyfocus.rs:629`) where Java asks `PackageManager.isPackage`
(`SkyfocusExecutor.java:131`); deleted packages and ignored prefixes were not probed.

**P2-4 (S3, marked honestly).** `--experimental_skyfocus_dump_post_gc_stats` is `unported!`;
project-file active directories fail in `crate::project`; one focuser test and four
integration tests are ignored with reasons.

## Verdicts

- Part 1, dependency resolution on the state-machine driver, at `2a0c6b0`: **STOP** on P1-1.
  The re-check runs the failing cases of `tmpl/de`, `de2`, `de3` (which also covers P1-2) and
  the cold and after-edit dep groups.
- Part 2, Skyfocus, at `2a0c6b0`: **STOP** on P2-1.
