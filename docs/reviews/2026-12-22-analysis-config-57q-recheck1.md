# Re-check 1: analysis, config, server and Starlark patches, checkpoint 57p to 57q

- Role: reviewer (read-only), review sub-agent for T3 thread 96e01b5f-1991-4cd5-819f-4ce29442dc48.
  Re-check of the STOP in `docs/reviews/2026-12-22-analysis-config-57p.md` (bound to `d8173047`).
- Model: Fable 5.2.
- Commit read: `e7fac18c19d2eee3af870ae2af0e48d37a15e00d` (57q), against
  `d817304714132579b7f27f4b0b5757050b30dbe5` (57p). The range has 143 files, +7593/−1066.
- How read: `git diff d8173047 e7fac18c -- <path>` and `git show e7fac18c:<path>`; the working
  tree was not read as the thing under review. Java at `~/.cache/blaze/src/bazel-9.3.2`. For the
  patch file, a `git archive` of `third_party/starlark-rust` at e7fac18c under
  `~/.cache/blaze/work/review-analysis-57q/tree/`, compared with the crates.io sources already in
  `~/.cargo/registry`. No Cargo, no Bazel or Blaze process, no network, no subagent. So no test
  was run: "un-ignored" below means the attribute is gone and the test body follows Java, not
  that I saw it pass.
- Marker lines: a read-only script checked all 642 marker lines added in the range against the
  Java file and line they cite.
- Start: Tue Dec 22 09:21:15 PM MST 2026. End of reading: Tue Dec 22 09:28:05 PM MST 2026
  (both from `date`).

## State of the earlier findings

| Finding | State | Evidence |
| --- | --- | --- |
| S2-1 (blocking), ten ignored tests | **closed** | below |
| S2-2, `setBaselineConfiguration` order | **closed** | below |
| S2-3, `drainChangedFiles` call sites | **closed** | below |
| S4-1, marker lines and test prefixes | **open in part** | the listed items are fixed; see S4-1 below |
| S4-2, `{:?}` in `wrap_exception` | **answered** | below |

**S2-1, closed.** `crates/blaze_build_config/tests/platform_mapping_function_test.rs` has no
`#[ignore]` at e7fac18c. The stand-in is gone: `create_build_options` (:157) calls the harness's
`BuildViewTestCase::create_build_options`
(`crates/blaze_sky_top/src/testing/build_view_test_case.rs:1984`), which is Java's
`BuildViewTestCase.java:462` and makes no configuration. I compared the ten tests with
`PlatformMappingFunctionTest.java`: the mapping files, arguments and expected values (`"one"`,
`"something_new"`, `"mapped_value"`, `["from_mapping"]`, `@bazel_tools//tools:host_platform`) are
Java's literals. The `hasCauseThat()` note is kept.

**S2-2, closed.** `crates/blaze_sky_top/src/skyframe_executor.rs:2167-2196` sets
`BASELINE_CONFIGURATION` (and the client copy) before `adjust_for_exec_with_evaluator` and the
exec value after it, as `SkyframeExecutor.java:1539-1541`. The new test
`failing_exec_transition_load_leaves_the_new_baseline_injected`
(`crates/blaze_sky_top/src/tests/baseline_configuration_test.rs:82`) tests Java's behaviour: with
an exec transition that fails to load, the call returns the error, the graph's baseline is the new
one (`opt`) and the exec baseline is still the previous one (`dbg`). It is not a Java test and
says so.

**S2-3, closed.** Place and condition of each call are Java's:
- Merged path: `crates/blaze_buildtool/src/buildtool/execution_tool.rs:835-836`, inside
  `prepare_for_execution_phase`, after `createBuilder` and before `detectModifiedOutputFiles`,
  only when `merged` (`ExecutionTool.java:314`; the path without merging has no drain after its
  `createBuilder` at :406).
- `executeBuild`: `crates/blaze_runtime/src/commands/build.rs:2901`, unconditional, right
  after the listeners' `executionPhaseStarting` (`ExecutionTool.java:452`).
- Command end: `skyframe_executor.rs:321` (`SkyframeExecutor.java:1198`).
- Both callers of `prepare_for_execution_phase` in `build.rs` (:2645, :3520) pass the executor's
  drain. `changed_files_message_order_test.rs` covers both paths and is labelled as not a Java
  test.

**S4-2, answered.** The owner's claim holds. `wrap_exception`
(`crates/blaze_sky_loading/src/package_manager.rs:722`) gets a `SkyKey` or the
`EvaluationResult`; `SkyKey`'s `Debug` delegates to the key (`blaze_skyframe/src/lib.rs:608`).
`PackageKey`'s `Debug` writes the identifier's `Display`, the port of
`PackageIdentifier.java:267` (`package_function.rs:94`); `TargetPatternKey`'s `Debug` is
`TargetPatternValue.java:249` (`target_pattern_function.rs:355`, with the filtering policies'
`toString`); `EvaluationResult`'s `Debug` is `EvaluationResult.java:142`
(`evaluation_result.rs:90`). One part still differs and is marked there with a PORT line: the
values of `resultMap` print as `<value>`.

## Findings at e7fac18c

### S1 (wrong output or behaviour on valid input)

**S1-1 (blocking). Two users of the factory still write locally without the redirect warning.**
Java routes every instrumentation output through
`InstrumentationOutputFactory.createInstrumentationOutput`, which with
`--redirect_local_instrumentation_output_writes` and no redirecting builder (Bazel has none)
reports "Redirecting to write Instrumentation Output on a different machine is not supported.
Defaulting to writing output locally." (`InstrumentationOutputFactory.java:140-155`). The range
ported the factory and moved five sites onto it. Two more Java users still open the file
directly and never read the flag:
- `crates/blaze_runtime/src/commands/build.rs:2438-2446`, `install_explanation_handler`
  (`ExecutionTool.java:811-822`, name `"explain"`, `WORKSPACE_OR_HOME`).
- `crates/blaze_runtime/src/commands/bep.rs:1686-1694` and the BEP file transports it feeds
  (`BuildEventServiceModule.java:1037-1049`, `WORKSPACE_OR_HOME`, `createParent=true`).

So `build --explain=x --redirect_local_instrumentation_output_writes`, or the same flag with
`--build_event_json_file=x`, prints one WARNING per output in Bazel and none in Blaze. The flag
is read nowhere outside `instrumentation_output_factory.rs`, `profiler_init.rs:511` and
`bazel_modules.rs:256`, and the message text exists only in the factory. This is older than the
range (the two sites were not touched), and I did not catch it at 57p. Fix: call the runtime's
factory at both sites. Not checked: `DumpCommand.java:392` (`starlark_heap`) and
`BuildTool.java:1420` (`remote_cache_jsonlog`), the other two Java users; they need the same read.

### S2 (deviation masked today)

**S2-4. An unset tools repository does not reach the one Java reader that accepts null.**
`crates/blaze_packages/src/native_rules/rule_class_provider.rs:136-138` now builds the provider
with no tools repository, as `ConfiguredRuleClassProvider.java:526-564` does; that part holds.
The PORT note at :174 says Java's "reader fails where it uses the value". One reader does not:
`RepositoryMappingFunction.java:85` returns `DEFAULT_VALUE_FOR_BUILTINS_REPO` when
`ruleClassProvider.getToolsRepository() == null`. The port of that branch
(`crates/blaze_sky_loading/src/repos.rs:343`) reads the loading configuration, whose value is
the constant `Some(BAZEL_TOOLS)` (`crates/blaze_sky_loading/src/skyframe_executor.rs:194`), not
the provider's. In a runtime whose modules set no tools repository (the dispatcher tests'), the
builtins repository mapping would therefore take `@bazel_tools`'s mapping where Java takes the
default. Masked: every Bazel runtime sets `@bazel_tools`, and I found no non-test caller of the
panicking getter. The wiring is older than the range; the range made the unset state reachable.
Fix: take the loading configuration's value from the provider (an `Option` getter), and correct
the note. Not blocking.

### S3 (missing port, not marked)

**S3-1. `InstrumentationOutputFactoryTest` is not ported.** The class was ported in this range
(`crates/blaze_runtime/src/instrumentation_output_factory.rs`); its JUnit class
(`src/test/java/com/google/devtools/build/lib/runtime/InstrumentationOutputFactoryTest.java`, 8
tests) has no port and no `#[ignore]` entry at e7fac18c. `docs/decisions.md` (:5638) names the 8
tests as the reason for porting the class. Not blocking.

### S4 (style)

**S4-1, open in part.** Every item listed in the earlier report is fixed and each now cites the
declaration line (checked against the Java file: `AnalysisTestCase.java:656`,
`QueryCommandUtilsTest.java:34/:38`, `UniverseScopeTest.java:54`, `FileType.java:154`,
`SequencedSkyframeExecutorFactory.java:33`, `SkyframeTargetPatternEvaluator.java:166`, the two
escaper tests and the `BuildViewTestCase.java:462` cites with their `src/test/java/` prefix).
The 409-line change added the prefix but kept the old line numbers. Of the 374 marker lines the
range added in `blaze_sky_top`, 282 cite a line carrying the member's name; 92 do not, and about
59 of those are not inside the member at all (blank, `}`, an annotation, a doc comment, or
another member's declaration). The 6 in `blaze_sky_analysis` and 2 in `blaze_analysis` are all
correct. Examples:
- `crates/blaze_sky_top/src/testing/mock_tools_config.rs:29, :48, :56, :75, :89`:
  `MockToolsConfig.java:39, :64, :69, :94, :102`; the declarations are :40, :66, :71, :98, :106.
- `crates/blaze_sky_top/src/testing/scratch.rs:120`: `Scratch.java:224` for `linesAsString`
  (:230).
- `crates/blaze_sky_top/src/testing/build_view_test_case.rs:1003`: `MoreAsserts.java:380` is
  `eventsToString`, cited for `assertContainsEventWithFrequency`.
- `crates/blaze_sky_top/src/testing/configuration_test_case.rs:151`:
  `ConfigurationTestCase.java:218` is `parseBuildOptions`, cited for `createRaw`.
- `crates/blaze_sky_top/src/tests/starlark_subrule_test.rs:157`: `StarlarkSubruleTest.java:1934`
  is a string inside another test, cited for `getProvider`.
- New in the range, `crates/blaze_sky_top/src/tests/compile_build_variables_test.rs`: 14 of its
  18 test markers are one to four lines early (:62 for :64, :82 for :84, :103 for :104, :185,
  :209, :229, :250, :274 for :276, :297 for :300, :319 for :323, :375, :398, :416, :502).
- `crates/blaze_packages/src/attribute/aggregating_attribute_mapper.rs:875, :878`:
  `CollectionUtilsTest.java:30` is `@Test` (:31), :39 is blank (:40).
- `crates/blaze_runtime/src/profiler_init.rs:199, :202` (new): `InstrumentationOutput.java:24,
  :27` are doc comments; the declarations are :25 and :28. The older pair at :223 and :235
  cites the same two lines with the member names swapped.
Fix: cite the declaration line. Not blocking.

## Part B: what holds

- **Unset tools repository** (`rule_class_provider.rs`): the provider builds, as Java's
  `Builder.build` does with a null field; `BlazeRuntime.java:1722-1728` builds it for every
  runtime. See S2-4 for the one reader.
- **`InstrumentationOutputFactory`**: fields, `DestinationRelativeTo`, the redirect branch and
  its warning text, the four base directories, the two `checkNotNull` messages and the
  `java.io.tmpdir` default follow `InstrumentationOutputFactory.java:29-245`;
  `InstrumentationOutputBuilder`'s three default methods match the interface. The suppliers are
  set where `BlazeRuntime.java:1712-1717` sets them and the factory is made at :1789. The five
  sites pass Java's arguments: Starlark CPU profile (`BlazeCommandDispatcher.java:452-462`), the
  profile's four cases (`BlazeRuntime.java:380-418`), thread dumps
  (`ThreadDumpModule.java:266-281`), the command log (`CommandLogModule.java:70-80`). Declared
  with PORT lines: no uploader parameter; a view of the environment instead of the environment;
  `/tmp` as a constant for `java.io.tmpdir` (no user of `TEMP_LOGGING_DIRECTORY` exists in
  `src/main` at the pin, so it cannot be observed).
- **Transitions keep their own semantics**: `transition()` and `exec_transition()` take the
  calling thread's semantics (`ConfigGlobalLibrary.java:71, :109`), the value carries them
  (`StarlarkDefinedConfigTransition.java:381-397`), the frozen copy keeps them
  (`blaze_analysis/src/config/transitions.rs:1364`), and `evaluate` makes its thread with them
  (`:563`; `blaze_build_config/src/starlark_transition.rs:1568-1575`). The analysis-test kind has
  none and returns before that read. The removed `semantics` parameters had no other use.
- **`RecursivePkgKey`**: the check is Java's `checkArgument` at `RecursivePkgKey.java:44`, first
  in the constructor; the test has Java's six valid and four invalid cases.
- **`duplicated_elements_of`**: generic over the element; the test has Java's six cases
  (`CollectionUtilsTest.java:31-38`), compared as sets as Java does.
- **New test ports** compared with Java, names in snake_case and literals equal:
  `CompileBuildVariablesTest` (18 tests, all read side by side), `AndroidConfigurationTest` (2,
  with `OptionsTestCase`'s helpers), `FileSymlinkCycleUniquenessFunctionTest`,
  `RecursivePkgKeyTest`; by a literal-and-name comparison `RegexUtilTest`, `SpellCheckerTest`,
  `TestSizeTest`, `WindowsPathOperationsTest` (`testGetLongPath` is ruled `windows` in
  `docs/not-ported.md`).
- **`#[ignore]`**: the range removes 16 and adds 1
  (`crates/blaze_actions/tests/artifact_factory_test.rs`, another owner's crate); its reason is
  true at e7fac18c (`MapBasedActionGraph` is in `blaze_sky_top/src/artifact_conflict_finder.rs:29`,
  `ActionConflictException` in `blaze_analysis`).
- **`unported!(`, `unimplemented!(`, `todo!(`** added in the range: four `unported!`, all in
  `crates/blaze_skyframe/src/evaluator.rs`; none elsewhere.
- No guessed value, weakened assertion or corpus-specific shortcut seen in the files read.

## What was not read last time

- **`third_party/starlark-rust/patches/blaze.diff`**: unchanged in the range. Regenerated from
  the tree at e7fac18c with the README's command, it equals the committed file in every line
  except the timestamp on each of the 107 `+++` headers (my copy came from `git archive`, so
  every file has a new time; the patch owner's two are the same kind of difference). 101 patch
  numbers appear, up to 0106. One property of the command, not a finding: six files that exist
  only in the vendored tree (`java_call.rs`, `java_type_check.rs`, `java_timsort.rs`,
  `spell_checker.rs`, two `.tsv`) appear as "Only in" lines, so their content is not in the
  diff.
- **Tail of `trim_test_configuration_test.rs`**: read from the `config_setting` tests to the
  end against `TrimTestConfigurationTest.java:736-1040`. All 19 Java tests are present with
  their declaration lines, BUILD texts and expected sizes; the one `#[ignore]` is the dated one
  from before.
- **The nine small ports**: literals and names compared by script, then by eye where the script
  flagged a difference. `GccParamFileEscaperTest`, `WindowsParamFileEscaperTest` (`\f` and
  `\u000B` are written `\x0c`, `\x0b`), `UniverseScopeTest`, `QueryCommandUtilsTest`,
  `Blake3HasherTest`, `ModifiedFileSetTest`, `RecordingOutErrTest`, `FingerprintTest`: equal.
  `MemoryProfilerTest`: the values are equal; the Rust tests pass the parsed pairs instead of
  the converter's text and take no pattern argument.

## Not read

- Other owners' files in the range: `blaze_skyframe`, `blaze_actions`, `blaze_exec`,
  `blaze_remote`, `blaze_sky_exec`, `blaze_util`, `blaze_bep`, `blaze_query*`,
  `blaze_repo_rules`, `blaze_rules`, and the output-directory helper and action-cache throttle
  wiring that passes through `execution_tool.rs`, `build.rs` and `command_environment.rs`.
- `crates/blaze_sky_top/src/testing/*` beyond its marker lines and `create_build_options`.
- `interrupted_failure_details.rs` tests after the first 50 lines (carried over, still unread).
- Whether the 45 dispatcher tests pass: no Cargo in this role.
- The oracle was not run for S1-1; the finding rests on the Java and the Rust text.

## Counts

S1: 1. S2: 1. S3: 1. S4: 1 (S4-1, open in part). Earlier findings: 3 closed, 1 answered, 1 open
in part.

## Verdict

**STOP**, bound to `e7fac18c`.

Blocking finding: S1-1 (the `--explain` file and the build event files are written without the
factory, so `--redirect_local_instrumentation_output_writes` gives no warning there). I made it
blocking because it is wrong output on valid input in the class this range ported, and the fix
is two call sites. It is older than the range. The earlier blocker, S2-1, is closed, and nothing
else found here blocks: S2-4, S3-1 and the rest of S4-1 each need a fix or a recorded ruling.
