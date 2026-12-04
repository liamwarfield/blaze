# Response: server lifetimes and step-count wiring (review 2026-12-03, commit 94787e8)

Implementer: server-5 (Opus 5.5). Tree: HEAD a65d3e86 plus uncommitted work. Binary for the
oracle comparison: `~/.cache/blaze/work/server-5/blaze-rel` (release build of that tree, 2026-12-03).
Oracle: `~/.cache/blaze/oracle/bazel-9.3.2-linux-x86_64`. Probe: `~/.cache/blaze/work/server-5/probe-st.sh`
(workspace `ws9`, one output root per side, `--max_idle_secs=60`, shut down at the end);
records `probe-st-bazel.txt` and `probe-st-blaze.txt` in that directory.

## ST-1: the class of the limit's exception — fixed

Java's subclasses of `NoSuchPackageException` are kinds of one struct in Blaze
(`NoSuchPackageKind`, `crates/blaze_packages/src/exceptions.rs`). `PackageValidator.InvalidPackageException`
had no kind (a type alias), so it printed as its superclass.

- `NoSuchPackageKind::InvalidPackage` (PackageValidator.java:28) and its constructors
  `NoSuchPackageException::invalid_package` / `invalid_package_with_detailed_exit_code`
  (PackageValidator.java:29, :33).
- `NoSuchPackageKind::java_class_name` gives every kind's Java class name (`Class.getName()`, so
  `PackageValidator$InvalidPackageException`); `no_such_thing_java_class_name`
  (`blaze_analysis/src/toolchains/toolchain_exception.rs`) uses it instead of its own match, so
  the four callers that print `Throwable.toString` (toolchain type, platform, constraint value,
  build-setting lookups) print the class of every kind.
- `PackageFactory.afterDoneLoadingPackage` (`package_factory.rs`, PackageFactory.java:389) throws
  the new kind. Blaze has no other package validator (only `NoopValidator`), so this is the
  only place that throws it.
- The other subclasses at the pin: `BuildFileNotFoundException`,
  `BuildFileContainsErrorsException`, `InvalidPackageNameException` and `RepositoryFetchException`
  already had kinds and print their own names (now from the one table).
  `PackageValidator.InvalidPackagePieceException` extends `NoSuchPackagePieceException`, not
  `NoSuchPackageException`. Blaze throws its superclass (PORT note in `package_factory.rs`). Its
  class never prints: the oracle wraps it into a plain `NoSuchPackageException` on the way to the
  package ("cannot compute package //e: no such package piece <...>"). In `build -k` under lazy
  expansion the oracle prints `ERROR: com.google.devtools.build.lib.packages.NoSuchPackageException:
  no such package '@@bazel_tools//tools': cannot compute package @@bazel_tools//tools: no such
  package piece ...`, and Blaze prints the same.

Oracle against Blaze (`build --nobuild -k --jobs=4 --max_computation_steps=1 //e:all`, with and
without `--experimental_lazy_macro_expansion_packages=*`): every line is the same, including
`ERROR: com.google.devtools.build.lib.packages.PackageValidator$InvalidPackageException: no such
package '@@bazel_tools//tools': BUILD file computation took 41 steps, but --max_computation_steps=1`.

## ST-2: `existing_rule()` / `existing_rules()` under lazy macro expansion — fixed

`StarlarkNativeModule.existingRule` (StarlarkNativeModule.java:443) and `existingRules` (:515)
fail with "under lazy macro expansion, existing_rule[s]() is supported only in finalizer macros"
when the thread's `TargetDefinitionContext` is a `PackagePiece.ForBuildFile.Builder`
(`crates/blaze_packages/src/build/starlark_native_module.rs`). The two PORT notes that said
"not ported" are gone.

Oracle against Blaze, all the same (`query --output=label`, lazy = `--experimental_lazy_macro_expansion_packages=*`):

| Case | Oracle and Blaze |
|---|---|
| lazy, legacy macro calls `existing_rules()` | traceback, "Error in existing_rules: under lazy macro expansion, existing_rules() is supported only in finalizer macros", "cannot compute package //a: error in top-level package piece defined by //a:BUILD", exit 7 |
| lazy, legacy macro calls `existing_rule("x")` | the same for `existing_rule`, exit 7 |
| lazy, finalizer calls both | `//c:f //c:s //c:x`, exit 0 |
| lazy, symbolic macro calls `existing_rules()` | "existing_rules() can only be used while evaluating a BUILD file, a legacy macro, or a rule finalizer", "error in package piece for macro //d:y defined by //a:defs.bzl%symcall", exit 7 |
| eager, the four packages | `//a:l1 //a:l1_s`; `//b:l //b:x`; `//c:f //c:s //c:x`; the symbolic-macro error, exit 7 |
| `build --nobuild` lazy `//a:all` | the error, "Skipping '//a:all': ... Package 'a' contains errors", exit 1 |
| `query --max_computation_steps=5` lazy `//e:all` | "no such package 'e': cannot compute package //e: no such package piece <PackagePieceIdentifier.ForBuildFile pkg=//e>: BUILD file computation without expanding symbolic macros took 40 computation steps, but --max_computation_steps=5", exit 7 |

(In the record the oracle's last line for lazy `//a:all`, `ERROR: Evaluation of query "//a:all"
failed`, was cut by the probe's `head -12`: three " no actions running" progress lines took its
place. The oracle prints that line for `//b:all` and `//d:all`, and Blaze prints it for all three.)

### Sweep

- `StarlarkNativeModule.java`: every `Starlark.errorf` / `new EvalException` text (lines 115, 225,
  446, 518, 556, 558, 590, 600, 604, 610, 665, 878) is now in `starlark_native_module.rs`.
- Package pieces (`PackagePiece`, `PackagePieceIdentifier`, `NoSuchPackagePieceException`,
  `TargetDefinitionContext`, `MacroClass`, `MacroInstance`, `Package`, `EvalMacroFunction`,
  `PackageFunction`, `PackagePieceValue`): a script compared every exception text with `crates/`.
  The only texts Blaze lacks are two internal `IllegalStateException`s ("Unexpected packageoid
  type: ", PackageFunction.java:643; "TargetDefinitionContext has undetailed error from ",
  TargetDefinitionContext.java:798), which Java throws only on a broken invariant.
  `PackagePiece.ForMacro.checkMacroNamespaceCompliance` (PackagePiece.java:376) has no Rust port.
  It is not reachable at the pin: `ConfiguredTargetFactory` calls it on `target.getPackageoid()`,
  and `TargetLoadingUtil.loadTarget` loads the full package even under lazy expansion
  (TargetLoadingUtil.java:44, the TODO for issue 23852). So analysis only reaches
  `Package.checkMacroNamespaceCompliance`, which is ported.

## Tests

- `crates/blaze_sky_loading/src/tests/lazy_existing_rules_oracle_test.rs` (new, oracle values in
  its header): `existing_rules_in_legacy_macro_fails_under_lazy_expansion`,
  `existing_rule_in_legacy_macro_fails_under_lazy_expansion`,
  `existing_rules_in_finalizer_under_lazy_expansion`,
  `existing_rules_in_legacy_macro_without_lazy_expansion`,
  `max_computation_steps_of_a_package_piece` (message and class `NoSuchPackageException`).
- `computation_steps_oracle_test.rs`: every over-the-limit case also asserts the class
  `PackageValidator$InvalidPackageException`.
- Focused runs: `blaze_sky_loading --lib` 715 passed, 0 failed, 101 ignored; `blaze_packages`
  (all its test targets) 469 passed, 0 failed, 156 ignored. No Java JUnit test covers either text
  (`grep` of `src/test` at the pin).

## Not blocking (L-1, L-2, L-3, FilesystemValueChecker +2, S2): second round

Binary: `~/.cache/blaze/work/server-5/blaze-rel` (tree 2afb6ae9 plus uncommitted work, 2026-12-03,
see `blaze-rel.txt` there).

### L-1: execution is set up where Java sets it up — fixed

Java (BuildTool / ExecutionTool / SkymeldModule at the pin):
- `--nobuild` turns Skymeld off (SkymeldModule.java:44). The path without it constructs the
  `ExecutionTool` (its registries) and nothing else.
- A loading failure never constructs it.
- `init()` makes the `BlazeExecutor`, which logs `logSpawnStrategies` and `logActionContexts`.
- `prepareForExecution` (Skymeld: `BuildView.update` before `analyzeAndExecuteTargets`;
  otherwise `executeBuild`) runs `startBuild`, the action log directory, the action cache load,
  `createBuilder`, `detectModifiedOutputFiles`, the executor's preparation, and
  `configureResourceManager`.

Blaze created all of that with the command's `SkyframeExecutor`, and ran the output check in the
sync. Now Java's three steps are separate:
- `blaze_buildtool` `execution_tool.rs`:
  - `create_execution`, at `SkyframeExecutor` creation: the command's environment,
    `SandboxModule.beforeCommand`, and a `SkyframeActionExecutor` without contexts.
  - `PreparedExecution::construct_execution_tool` (`ExecutionTool.<init>`): the registries, which
    write `SpawnStrategyRegistry.<init>`.
  - `PreparedExecution::prepare_for_execution_phase` (`init()` + `prepareForExecution`): the two
    registry logs, `startBuild`, the action log directory, the action cache, the checker, the
    output check, the executor's preparation, and `configureResourceManager`.
  - `prepare_for_execution_with_action_cache` stays as the one-step form, for cquery and tests.
- `blaze_sky_exec` `SkyframeActionExecutor`: `new_unprepared` and `prepare_for_execution`; its
  per-build state is set once.
- `blaze_sky_top`:
  - `execution_phase.rs` `ExecutionState::{construct_execution_tool, prepare_for_execution_phase}`.
  - `incremental.rs`: the output check, `detect_modified_output_files`, runs once per command
    where execution starts, not in the sync.
  - `skyframe_executor.rs` `detect_modified_output_files`.
- `blaze_exec` `executor_setup.rs`: the registry is no longer logged when it is built.
- `blaze_runtime` `commands/build.rs`: the construction where `BuildTool` constructs the
  `ExecutionTool`; the preparation in the Skymeld hook and in `executeBuild`; `ExecutionTool`'s
  `AbruptExitException`s mapped as before (`query.rs` `execution_tool_failure_detail`).

Oracle against Blaze: `~/.cache/blaze/work/server-5/probe-l1.sh`, one server per side, seven
builds (`--nobuild`, a loading failure, a build, `--nouse_action_cache`, a build, a build after an
output was changed, `--explain`); java.log records of the registries, the action cache and the
output check, per command. The records and their order are equal in every command:
- `--nobuild` writes only `SpawnStrategyRegistry.<init>`;
- the loading failure writes none of them;
- "Loading action cache" comes after the registry logs and before the output check;
- the changed output gives "1 actions' outputs changed" and "Found 1 modified files".

The one difference is the declared one: 13 against 14 `logActionContexts` records (no
`SwigIncludeScanningContext`, B5 of `docs/server-default.md`).

### L-2: the tree deleter's pool — ported

`asynchronous_tree_deleter.rs`: Java's pool is a `ThreadPoolExecutor` with one core thread and an
unbounded queue. Such a pool never starts more than its core threads, so `setMaximumPoolSize`
(from `setThreads`) does not change what it does. The port runs the moved trees' deletion on one
daemon thread, `tree-deleter`, started with the first task, in order, with the profiler task
`trashPath.deleteTree`. `shutdown` logs the task count and closes the queue; queued deletions still
run, and nothing waits for them (`service.shutdown()`). Test:
`deletes_moved_trees_on_the_pool_thread` (no Java test exists for this class).

### L-3: the held action cache on the workspace — ported

- `PersistentActionCacheHolder` (`execution_tool.rs`) is `BlazeWorkspace.actionCache` and the
  methods that read and write it: `getPersistentActionCache`, `getOrLoadPersistentActionCache`,
  `initCommand`'s drop, `clearCaches`, and the GC idle task's set.
- `BlazeWorkspace` owns one (`workspace.rs`). `ExecutionToolConfig.persistent_action_cache` hands
  it to each command.
- Its users take it from their workspace: `dump --action_cache`, the dispatcher's
  `--nouse_action_cache`, the remote lease extension, Skyfocus, the GC idle task.
- `saveActionCache` saves the workspace's current field, as `BuildTool.java:682` passes it.
- The process-wide slot is gone.

### FilesystemValueChecker's two extra scanned nodes — the probes' environment

"scanned" is the number of nodes with a value in the graph (`inMemoryGraph.getValues()`,
FilesystemValueChecker.java:136). In the review's workspace (`probe-fsvc.sh`, `build //:good` twice,
then `dump --skyframe=count`), Blaze has one more `CLIENT_ENVIRONMENT_VARIABLE` node and one more
`REPOSITORY_ENVIRONMENT_VARIABLE` node: 633 against 631. The variable is `BLAZE_SERVER_MODE`, which
the review's Blaze runs export (`lib.sh blaze-daemon`) and its oracle runs do not. With the same
variable in the oracle's client environment the oracle has the nodes too (`SAME_ENV=1`). It is not
a port difference.

### S2: `count_computation_steps` in the semantics' equality — not observable

The field is on in every command of a server (`set_count_computation_steps_by_default` in
`server_main`). With one process per command (batch, in-process) nothing outlives the command:
- no kept graph;
- the build arena is released;
- no compiled module is stored process-wide (the review's own check).

Two commands that could compare semantics with different values of the field therefore never
meet. Within a command every key carries the same value. What prints or writes semantics does not
include the field:
- `info starlark-semantics` is built from `BuildLanguageOptions`;
- `semantics_fingerprint.rs` lists its own fields;
- the repository-rule digest uses that fingerprint.
