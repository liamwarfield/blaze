# Review: analysis, configuration and engine-side changes, checkpoint 57o to 57p

- Role: reviewer (read-only), review sub-agent for T3 thread 96e01b5f-1991-4cd5-819f-4ce29442dc48.
- Model: Fable 5.2.
- Commit read: `d817304714132579b7f27f4b0b5757050b30dbe5` (57p), against
  `b02f625e8ffbdcaef3dcda97b773046c5673de36` (57o). 125 files, +5412/−549 in the scope.
- How read: `git diff b02f625e d8173047 -- <path>`, `git show d8173047:<path>`, and a
  `git archive` of d8173047 under `~/.cache/blaze/work/review-analysis-57p/tree/`. The working
  tree was not read as the thing under review. Java at `~/.cache/blaze/src/bazel-9.3.2`. Oracle
  evidence: the recorded files under `~/.cache/blaze/work/config-cluster/`. No Cargo, no Bazel or
  Blaze process, no JVM, no network, no subagent. Marker lines were checked with a small read-only
  script (259 added markers).
- Start: Tue Dec 22 07:04:15 PM MST 2026 (`date`, as noted at the start; the reading spanned a
  context reset and this value was carried over it, not re-read).
- End: Tue Dec 22 07:11:44 PM MST 2026 (`date`, after the report was written).

## Findings

### S1 (wrong output or behaviour on valid input)

None found.

### S2 (deviation masked today)

**S2-1 (blocking). Ten Java tests ignored with a reason that is not true at the commit.**
`crates/blaze_build_config/tests/platform_mapping_function_test.rs:224, 253, 268, 299, 319, 346,
368, 402, 548, 566`. Each `#[ignore]` says it "needs BuildViewTestCase.createBuildOptions
(BuildViewTestCase.java:462, SkyframeExecutor.createBuildOptionsForTesting), private in
blaze_sky_top build_view_test_case.rs:1980". At d8173047 that method is
`pub fn create_build_options` (`crates/blaze_sky_top/src/testing/build_view_test_case.rs:1984`);
it was made public inside this same range (57o has only the private
`create_build_options_for_testing` at :1957). The file's own stand-in (:159-165) calls
`use_configuration`, which builds a configuration that Java's `createBuildOptions` does not, and
its doc comment repeats the untrue "until the harness's createBuildOptions is public".
Java: `PlatformMappingFunctionTest` (the tests of the ten names), `BuildViewTestCase.java:462`.
Fix: delete the stand-in, call the harness's `create_build_options`, remove the ten ignores (or
give each one that still cannot run its true reason). Also in this file: Java's
`hasCauseThat()` checks are done by message prefix (said in the file); keep that note.

**S2-2. `setBaselineConfiguration` injects in a different order from Java.**
`crates/blaze_sky_top/src/skyframe_executor.rs:2164-2190`. Rust computes
`adjust_for_exec_with_evaluator` first and sets `BASELINE_CONFIGURATION` and
`BASELINE_EXEC_CONFIGURATION` afterwards. Java (`SkyframeExecutor.java:1537-1541`) sets
`BASELINE_CONFIGURATION` first, then calls `adjustForExec`, then sets the exec value. Two
differences follow: when the exec transition fails to load, Java has already injected the new
baseline and Rust has injected nothing (the client copy also stays the old one); and the
evaluation inside `adjustForExec` runs in Java with the new baseline already injected. Masked
today because every command sets the baseline again before reading it. The order is older than
57o, but the function was changed in this range (the early return was removed), so it is
reported here. Fix: set `BASELINE_CONFIGURATION` (and the client copy) before the
`adjust_for_exec_with_evaluator` call, the exec value after it.

**S2-3. `drainChangedFiles` has one of Java's three call sites, with no marker for the other two.**
`crates/blaze_sky_top/src/skyframe_executor.rs:318` (in `notify_command_complete`) is the only
caller of `drain_changed_files` (:339). Java also drains before execution, at
`ExecutionTool.java:314` and `:452`, so a build's `ChangedFilesMessage` is posted before the
execution phase and does not count `FileStateKey`s dirtied later in the command. In Rust it is
posted at command end and counts them. No `// PORT:` line or `unported!` stands for the two
`ExecutionTool` sites; the note at `crates/blaze_sky_top/src/incremental.rs:893-897` (root's
ruling of 2026-12-22) covers only the command without an executor. Masked because only tests
subscribe to the message. Fix: call `drain_changed_files` at the ports of the two
`ExecutionTool` sites, or record a ruling and put one `// PORT: skipped (...)` line at each.

### S3 (missing port marked honestly)

None new. The ones seen are marked: `detailed_exit_code_of` recognises a fixed list of exception
classes (PORT note, `package_manager.rs`); template-dict prints are computed once where Java
computes at each read (PORT note); `PartialEq` on `AbruptExitException` is Blaze-only (said so).

### S4 (style)

**S4-1. Markers whose line does not carry the member's name.**
- `crates/blaze_runtime/tests/analysis_common/mod.rs:70`: `AnalysisTestCase.java:219` for
  `setRulesAvailableInTests`; line 219 is `useRuleClassProvider`, the method is at :656.
- `crates/blaze_cquery/src/commands/aquery_command.rs:202, :207`:
  `QueryCommandUtilsTest.java:33` (an annotation line) and `:37` (`@Before`).
- `crates/blaze_query/tests/universe_scope_test.rs:10`: `UniverseScopeTest.java:57` is a `}`.
- `crates/blaze_packages/src/types/file_type.rs:37` and
  `crates/blaze_rules/src/java/java_target_attributes.rs:27`: `FileType.java:153` is
  `@Deprecated`; the declaration is the next line.
- `crates/blaze_runtime/src/commands/query.rs:259`: `SequencedSkyframeExecutorFactory.java:32`
  is `@Override`.
- `crates/blaze_sky_loading/src/package_manager.rs:721`:
  `SkyframeTargetPatternEvaluator.java:165` is blank; the declaration is :166.
- Test-source paths written without the `src/test/java/` prefix:
  `crates/blaze_actions/tests/gcc_param_file_escaper_test.rs`,
  `crates/blaze_actions/tests/windows_param_file_escaper_test.rs`, and the
  `BuildViewTestCase.java:462` cites in `build_view_test_case.rs` and the platform mapping test.
Fix: cite the declaration line; give test paths their prefix.

**S4-2. Bug-report text of `wrap_exception` uses Rust debug formatting.**
`crates/blaze_sky_loading/src/package_manager.rs:742` formats the key and result with `{:?}`
where Java (`SkyframeTargetPatternEvaluator.java:166-200`) uses their `toString()`. Log text
only. Fix: use the ported `toString` forms, or say in a PORT line that the text differs.

## Checked and found holding

- Progress receiver (`SkyframeExecutor.java:3499-3580`): `dirtied` checks `ignoreInvalidations`
  and still counts `FileStateKey`s; `enqueueing`; `evaluated` applies the flag after the earlier
  steps; `changePruned` unconditional; `deleted` has no effect, as in Java. The flag is set and
  cleared only around the empty evaluation of `dropConfiguredTargetsNow`
  (`SequencedSkyframeExecutor.java:741/:756`).
- Build monitor: 100-file limit, set dropped at the limit, count always kept, `FILE_STATE` keys
  only, ordering by Java's path hash; new monitor at the field initializer and at the sync
  (`:448`, `:3063`); accrual at `handleChangedFiles` (`:4144-4145`); report from `dirtied`
  (`SequencedSkyframeExecutor.java:254`). (The drain points are S2-3.)
- Clean-build test and the diff-check notification (`:3832-3863`, text and 1 s delay).
- Removed memo in `dependency_resolver.rs` against `StarlarkExecTransitionLoader.java:78-113`;
  removed semantics copies: the stand-alone evaluators inject `STARLARK_SEMANTICS` themselves;
  every Java caller of `setBaselineConfiguration` has its Rust counterpart; no reader of the old
  client getter is left outside `skyframe_executor.rs`.
- `BuildFailedException` message and `isErrorAlreadyShown`, `BuildTool.java:564, :694, :700,
  :852, :931`, `SkyframeErrorProcessor.java:974-1021`; `ExecutionGraphModule` interrupt handling
  (`:291, :403, :412, :741, :783`); `InterruptedFailureDetails`.
- `JavaObject` in `starlark_transition.rs`: `Null` prints "None" only where a Starlark value is
  printed; dict, function and builtin `toString` (`Dict.java:649`, `StarlarkFunction.java:238`,
  `BuiltinFunction.java:206`); the new set variant.
- Patches 0104, 0105, 0106 against `BuiltinFunction.java:191-202`, `Eval.java:724-757`,
  `Resolver.java:1106-1117`, and against `PATCHES.md`; no other observable change seen in the
  `starlark/src` diffs; `provider_with_duplicate_fields_error` and
  `test_prelude_symbol_cannot_be_mutated` un-ignored with Java's texts.
- "No caller at the pin" claims, each by a bare-name grep over all of `src/`:
  `wasAnalysisCacheDropped`, `ActionGraphVisitor.visitArtifacts`,
  `initializeConsumedArtifactsTracker`, `LinePrefixingOutputStream`, the four
  `DefaultSyscallCache.Builder` setters, `LatestObjectMetricExporter`,
  `RuleDefinition.Metadata.empty`, `MissingInputFileException` in the platform mapping function.
  All hold.
- Oracle values: the four checksums and `a3d3b26` of `oracle_configurations_test.rs`, and the
  frozen-set texts of `stored_starlark_input_frozen_test.rs`, are each in the oracle recordings
  under `~/.cache/blaze/work/config-cluster/`.
- Harness: `AnalysisTestUtil` dummy workspace status literals; `AnalysisTestCase.java:282,
  :419-445` changes. `trim_test_configuration_test.rs` has the empty `update` in `set_up` at
  d8173047; no other fixture standing for `setRulesAvailableInTests` without it was found.
- Tests read in this last part: `build_file_change_pruned_at_macro_instance` against
  `EvalMacroFunctionTest.java:228-264` (same files, same edit, same-instance assert; one kept
  evaluator, said in the test); the four `AggregatingAttributeMapperTest` cases
  (`:317, :332, :354, :373`) and their two rule definitions (`:44, :54`), literals equal; the
  bundled-builtins test takes its expected names from the pinned `exports.bzl` files and says it
  is not a Java test; the two new `package_manager` tests and the `every_evaluator_test` guard
  tests say they are not Java tests; the `oracle_repos_test` ignore reason was only made longer.
- Non-Java tests are labelled. No corpus-specific shortcut (brotli, re2, workerd) found in the
  product changes. `blaze_shell/src/java_process.rs` comments: line cites only, no JDK wording.

## Not read, or not compared line by line

- `third_party/starlark-rust/patches/blaze.diff`: not checked against the tree.
- `crates/blaze_runtime/tests/trim_test_configuration_test.rs`: the tail of the diff (the
  `config_setting` tests) after about its first 640 lines.
- `crates/blaze_runtime/src/interrupted_failure_details.rs`: its tests after the first 50 lines.
- Read, but expected values not compared with the Java literals one by one:
  `GccParamFileEscaperTest`, `WindowsParamFileEscaperTest`, `UniverseScopeTest`,
  `QueryCommandUtilsTest`, `Blake3HasherTest`, `ModifiedFileSetTest`, `RecordingOutErrTest`,
  `MemoryProfilerTest`, `FingerprintTest` ports.
- `package_factory_test.rs`, `package_function_test.rs`: only the diff lines (a new parameter in
  four test validators, one un-ignore).

## Counts

S1: 0. S2: 3. S3: 0. S4: 2.

## Verdict

**STOP**, bound to `d8173047`.

Blocking finding: S2-1 (ten ignored Java tests whose reason is untrue at the commit). I chose to
make it blocking because the rule for this review names an untrue `#[ignore]` reason as a
finding, the test file was added in this range together with the change that made the method
public, and the fix is small. S2-2 and S2-3 do not block; each needs its fix or a recorded ruling with a
PORT line.
