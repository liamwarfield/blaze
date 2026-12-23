# Re-check 2: analysis, config, server and Starlark patches, checkpoint 57q to 57r

- Role: reviewer (read-only), review sub-agent for T3 thread 96e01b5f-1991-4cd5-819f-4ce29442dc48.
  Re-check of the STOP in `docs/reviews/2026-12-22-analysis-config-57q-recheck1.md` (bound to
  `e7fac18c`), which followed `docs/reviews/2026-12-22-analysis-config-57p.md` (bound to
  `d8173047`).
- Model: Fable 5.2.
- Commit read: `d371a8333916556e5be6b32d6aaa07e2168383e0` (57r), against
  `e7fac18c19d2eee3af870ae2af0e48d37a15e00d` (57q). `git diff --stat` gives 166 files,
  +8696/-1324 (the brief said 161).
- How read: `git diff e7fac18c d371a833 -- <path>` and `git show d371a833:<path>`; the working
  tree was not read as the thing under review. Java at `~/.cache/blaze/src/bazel-9.3.2`. No
  Cargo, no Bazel or Blaze process, no network, no subagent. So no test was run: "ported" and
  "un-ignored" below mean the test body follows Java, not that I saw it pass. The oracle results
  for S1-1 are the owner's report, not something I saw.
- Scripts (read-only, in `~/.cache/blaze/work/review-analysis-57r/`): `markers.py` (marker lines
  against the Java line they cite), `classify.py` (is a flagged marker inside the member it
  names), `testnames.py` (Rust `#[test]` names against the Java `@Test` methods), `literals.py`
  (Java string literals missing from the Rust port).
- Start: Tue Dec 22 10:43:28 PM MST 2026. End of reading: Tue Dec 22 10:48:20 PM MST 2026 (both
  from `date`).

## State of the findings of re-check 1

| Finding | State | Evidence |
| --- | --- | --- |
| S1-1 (blocking), factory users that opened their file directly | **closed** | below |
| S2-4, constant tools repository in `RepositoryMappingFunction` | **closed**; one sibling read left, see S2-5 | below |
| S3-1, `InstrumentationOutputFactoryTest` not ported | **closed** | below |
| S4-1, marker lines with old line numbers | **open in part** | below |

**S1-1, closed.** The three sites Blaze has now call the runtime's factory with Java's arguments,
at Java's place, and the warning goes to the command's reporter as an `Event.warn`:
- `--explain`: `crates/blaze_runtime/src/commands/build.rs:2448-2470`, name `"explain"`,
  `WORKSPACE_OR_HOME`, `append` and `internal` unset (`ExecutionTool.java:811-822`). The factory
  is called before the stream is opened, so the warning comes before
  `Writing explanation of rebuilds to '...'` (`build.rs:2471`, `ExecutionTool.java:832`), and the
  `Cannot write explanation of rebuilds to file` warning keeps its place. The one caller is
  `build.rs:2892`, after `Building...`, as `ExecutionTool.java:419-424`.
- Build event files: `crates/blaze_bep/src/bep_module.rs:208-227` has `BuildEventFileType` and
  the trait `BuildEventOutputStreamFactory` (`BuildEventServiceModule.java:162, :1016-1017`);
  the three `create` calls at `:318, :340, :362` pass `TEXT`, `BINARY`, `JSON`; `open_output` is
  gone. The implementation is `crates/blaze_runtime/src/commands/bep.rs:2913-2948`: the three
  names (`build_event_text_file`, `build_event_binary_file`, `build_event_json_file`),
  `WORKSPACE_OR_HOME`, `createParent=true`, a buffered stream
  (`BuildEventServiceModule.java:1029-1049`). `LocalInstrumentationOutput.createOutputStream`
  creates the parent (`profiler_init.rs:95`, `LocalInstrumentationOutput.java:64-66`), so the
  removed `create_directory_and_parents` is not lost.
- `dump --skylark_memory`: `crates/blaze_runtime/src/commands/dump.rs:138-161`, name
  `"starlark_heap"`, `WORKSPACE_OR_HOME`, after the rule statistics and before the memory dump
  (`DumpCommand.java:388-405`). The output is made and not opened, which is what
  `dumpStarlarkHeap` does without an allocation tracker (`DumpCommand.java:697-704`).
- `BuildTool.java:1420` (`remote_cache_jsonlog`) has no port, and none is owed for this finding:
  the constructor that holds it runs only when the remote analysis cache mode is not `OFF`
  (`BuildTool.java:1308-1326`), which is out of scope by the ruling of 2026-11-19
  (`crates/blaze_sky_top/src/build_tool.rs:710-715`). The brief said the owner moved this site;
  there is no such site in the tree at d371a833, and `--remote_analysis_json_log` has no reader
  outside `blaze_optdefs`.
- The warning text exists once, in the factory, equal to
  `InstrumentationOutputFactory.java:153-155`. Callers of the factory at d371a833:
  `bazel_modules.rs:274`, `bep.rs:2935`, `build.rs:2452`, `dump.rs:150`, `dispatcher.rs:539`,
  `profiler_init.rs:512, :543`, `thread_dump_module.rs:390`.
- `crates/blaze_runtime/tests/instrumentation_output_redirect_test.rs` (3 tests, not Java tests,
  labelled so) checks the order for `--explain`, one more warning with a build event file, and
  for `dump` the warning right after the developer warning.
- Oracle evidence as reported by the owner, not seen by me: with the flag, `build --explain`
  printed the warning twice and then the INFO line on both sides; `--build_event_json_file` two
  warnings on each side; `dump --skylark_memory` one on each side; all exit 0. I did not work
  out from the text which other output accounts for the second warning of a build.

**S2-4, closed.** `RuleClassProvider::get_tools_repository_or_null`
(`crates/blaze_packages/src/native_rules/rule_class_provider.rs:296-302`) gives the unset value
as `None`; `LoadingFunctionsConfig` takes it from the provider
(`crates/blaze_sky_loading/src/skyframe_executor.rs:194-195`), and the branch at
`crates/blaze_sky_loading/src/repos.rs:343-348` returns the default builtins mapping, as
`RepositoryMappingFunction.java:83-87`. The PORT note at `rule_class_provider.rs:174-177` now
names the reader that accepts null. Tests: `builtins_mapping_without_tools_repository_is_the_default`
and `tools_repository_comes_from_the_rule_class_provider`
(`crates/blaze_sky_loading/src/tests/oracle_repos_test.rs:112, :133`), not Java tests.

**S3-1, closed.** `crates/blaze_runtime/tests/instrumentation_output_factory_test.rs` has the
eight methods of `InstrumentationOutputFactoryTest.java` under their Java names. Compared one by
one: output names (`output`, `output-baseoutput`, `output-absolute`, `output-relative`, `local`,
`bep`), destinations (`output-file`, `link-to-output`, `/tmp/absolute-path-output`,
`relative-output`, `/file`), the base each expected path is taken from, `/tmp` against
`JAVA_IO_TMPDIR`, the four cases of `successfulFactoryCreation` and the warning text are Java's.
Declared with PORT lines: a view of the environment built by the test in place of
`runtimeWrapper.newCommand()`; `@TestParameter` values run in a loop inside one test; the mock
output is identified by its address; no uploader argument. The first two tests expect a panic
with `NullPointerException`; Java's string there is the assertion's failure message, not an
expected message, so nothing is weaker.

**S4-1, open in part.** What the range did is right; what is left is older.
- All 968 marker lines added in the range (every crate): 953 cite the line carrying the member's
  name; 14 cite a statement inside the member they name (a site cite, for example
  `RepositoryMappingFunction.java:85`); 1 is the compact constructor of a record
  (`ModuleActionContextRegistry.java:204`), which is correct. None cites a line outside its
  member. That covers the three marker steps (`blaze_sky_top`, the patch owner's files, the 22
  `blaze_exec` test files) and the new test files.
- The `blaze_sky_top` files named in re-check 1 are fixed: `mock_tools_config.rs`, `scratch.rs`,
  `configuration_test_case.rs`, `starlark_subrule_test.rs` and `compile_build_variables_test.rs`
  have no flagged marker; `build_view_test_case.rs` has six site cites inside long methods.
- Not fixed, both named in re-check 1, in files the range did not touch:
  `crates/blaze_packages/src/attribute/aggregating_attribute_mapper.rs:875, :878`
  (`CollectionUtilsTest.java:30, :39`; the declarations are :31 and :40) and
  `crates/blaze_runtime/src/profiler_init.rs:199, :202, :223, :235`
  (`InstrumentationOutput.java:24, :27` are doc comments; the declarations are :25 and :28, and
  the pair at :223/:235 has the two member names swapped).
- Older than both ranges, found by running the script over whole files:
  `aggregating_attribute_mapper.rs:749-848`, eleven cites of `DelegatingAttributeMapper.java`
  that are each one member off, two of them (`:761`, `:766`) citing lines 105 and 110 of a file
  of 99 lines. In `blaze_sky_top` as a whole, 3,509 marker lines: 2,980 cite the name line, 263
  are site cites inside their member, 107 sit one to six lines before the declaration, and 153
  more are flagged by a heuristic that also flags site cites in methods whose declaration spans
  several lines (so that number is an upper bound). Checked by hand: `build_view.rs:137`
  (`AnalysisResult.java:133` for `getTargetsToTest`, declared at :103); `build_view.rs:167`
  (`AnalysisResult.java:204`, the file has 201 lines, declaration :154); `incremental.rs:710`
  (`InMemoryMemoizingEvaluator.java:212`, the file has 204 lines); `incremental.rs:2509`
  (`SkyframeExecutor.java:1363` for `isEmptyOptionsKey`, declared at :1385);
  `target_pattern_phase.rs:311, :312` (`TestExpansionValue.java:85, :90` for :86, :91);
  `analysis_failure_event.rs:130` (`AnalysisFailureEvent.java:117` for :115). The files with the
  most flagged lines are `build_view.rs`, `skyframe_executor.rs`, `target_pattern_phase.rs`,
  `incremental.rs`, `skyframe_build_view.rs`, `build_tool.rs`, `execution_seam.rs`,
  `skyframe_error_processor.rs`; the list is `skytop.cls` in the scratch directory.
Fix: cite the declaration line. Not blocking.

## Findings at d371a833

### S1 (wrong output or behaviour on valid input)

None.

### S2 (deviation masked today)

**S2-5. `BzlLoadFunction` still gets `@bazel_tools` when the provider has no tools repository.**
`crates/blaze_sky_loading/src/skyframe_executor.rs:406-409` builds `BzlLoadConfig` with
`config.tools_repository.clone().unwrap_or_else(|| BAZEL_TOOLS.clone())`. Java passes
`ruleClassProvider.getToolsRepository()` as it is, null included, to the `BzlInitThreadContext`
(`BzlLoadFunction.java:901-908`). It is the same guess that S2-4 removed one field away. Masked:
every Bazel runtime sets `@bazel_tools`. Known to root (`docs/decisions.md`, entry of 22:19,
item 3: a second step of config's, not in 57r). Not blocking.

**S2-6. `FileType.of(ext)` types compare by value; Java's compare by reference.**
`crates/blaze_packages/src/types/file_type.rs:17-29`: two `FileType::of(&[".a"])` are equal, and
a one-extension type equals the list type of the same extension. In Java `SingletonFileType`
has no `equals` (`FileType.java:55-71`), so two `FileType.of(".a")` differ, and neither equals
`FileType.of(ImmutableList.of(".a"))`. The difference reaches `FileTypeSet::of`
(`file_type.rs:303-313`), which drops the second of two such types where
`ImmutableSet.copyOf` keeps both (`FileTypeSet.java:76-90`), so the set's extension list would
be shorter. Matching is the same either way. Declared with a PORT line, so it is honest; it is
a deviation all the same. Masked: I found no place at the pin that puts two equal singleton
types into one set. Not blocking.

The rest of the rewrite follows the Java: `NO_EXTENSION` (`FileType.java:34-41`), `apply` on
Linux (`:115-127`), `contains` with its `checkState` text (`:182-192`), the four `filter` forms,
`except`, the three `filterList` forms with the empty case (`:267-275`), `toString` (`:103`).
`filter` and `except` return a `Vec` where Java returns a view, declared.

### S3 (missing port, marked)

**S3-2. `GlobDescriptorTest.testCreateReturnsInternedInstances` is ported without the assertion
it is named for.** `crates/blaze_sky_loading/tests/glob_descriptor_test.rs:34` drops
`assertThat(sameCopy).isSameInstanceAs(original)` (`GlobDescriptorTest.java:68-75`) with a PORT
line (keys are not interned, `globs.rs:939`), and does not build `sameCopy` at all, so not even
equality of an equal copy is checked. The test runs and passes on the half that is left. By the
rule for these ports a test that cannot hold is `#[ignore = "owed: ..."]` or gets a ruling;
at the least the equal copy should be asserted equal. `testSerialization` is left out under the
`serialization` category, which is ruled. Not blocking.

**S3-3. `LexerTest.testStringLiteralUnquote`** is `#[ignore = "owed: StringLiteral.unquote ..."]`
with an empty body (`crates/blaze_starlark/tests/lexer_test.rs:937-940`). Honest; listed.

### S4 (style)

**S4-1**, carried, see above.

**S4-2. `fetch_fails_with` checks `contains` where Java checks equality.**
`crates/blaze_repo_rules/tests/starlark_repository_context_test.rs:78-86`. The nine tests
un-ignored in the range (`testPatch` to `testSymlink`) use it for messages that Java compares
with `isEqualTo` on the cause (`StarlarkRepositoryContextTest.java:404-407, :421-427` and
others). The helper is older than the range and says so in its comment. The texts themselves are
Java's, with the repository directory in place of `/outputDir`.

## What holds in the rest of the range

- **Non-incremental sweep** (`crates/blaze_sky_top/src/skyframe_build_view.rs:845-953`,
  `incremental.rs:238-242, :1142-1145`): without incremental state the evaluator keeps no edges
  (`SequencedSkyframeExecutor.java:229`) and `collectActionLookupValuesInBuild` sweeps every done
  node with a value whose key is an `ActionLookupKey` (`SkyframeExecutor.java:3689-3701`),
  including the template expansion and coverage report keys. Sequential where Java is parallel,
  declared; the order is not defined in Java either. Both callers pass it (`:288`, `:2017`). The
  test `non_incremental_sweep_test.rs` is labelled as not a Java test. The engine's
  `for_each_done_value` was not read.
- **Step uc** (three aspect test files): the tests' `update` now passes the options of
  `useConfiguration` and not the target configuration, as `AnalysisTestCase.java:420-422`. Test
  files only.
- **New test ports**, names against the Java class by script and literals by script, then by eye
  where flagged: `ComposingTransitionFactoryTest` (7, read side by side), `FileTypeTest` (19,
  read side by side; the Linux branch of each `OS.getCurrent()` test), `ClassNameTest` (2),
  `JavaOptionsTest` (1), `ProtoConfigurationTest` (4), `ConfigurationFragmentPolicyTest` (4),
  `ContextGuardedValueTest` (9), `BlazeDirectoriesTest` (2), `LocalRepositoryLookupFunctionTest`
  (2), `PackageErrorMessageFunctionTest` (3), `PathPackageLocatorTest` (7), `ParallelVisitorTest`
  (2), `FileLocationsTest` (4), `LexerTest` (35, one ignored; the escapes Java writes as
  `\u0080` or `\200` are `\u{80}` here), the 17 methods of `RuleClassTest` in
  `rule_class_unmatched_test.rs` (the other 24 are in `src/rule_class/tests.rs`),
  `ArtifactFactoryTest.testSetGeneratingActionIdempotenceNewActionGraph` moved to
  `blaze_sky_top` (read side by side). No missing method other than the ones named in S3-2 and
  `StringUtilTest.listItemsWithLimit` (ported in `blaze_sky_exec` by the decisions entry).
- **`#[ignore]`**: 341 lines at e7fac18c, 333 at d371a833. The range removes ten (nine
  repository context tests, one in `artifact_factory_test.rs`) and adds one (S3-3).
- **`unported!(`, `unimplemented!(`, `todo!(`**: none added in the range.
- **`docs/not-ported.md`, "Added on 2026-12-22"**: six dead-at-the-pin rows checked by a
  bare-name grep over `src`, `tools` and `third_party` of the pinned source. `ComparingTransition`:
  its own file, its BUILD rule, its test and its test's BUILD, and three comment lines of
  `FunctionTransitionUtil.java:673-679`. `TestProgress`: its own file, its BUILD rule, its test,
  and an unrelated proto message of the same name. `containsHyphen`: `Util.java:68` and
  `UtilTest.java:31-32`. `SearchPath`: its file, its test, and a Python function of the same name
  in `tools/python/python_bootstrap_template.txt`. `StripedKeyedLocker`: its file and its test.
  `RequestBatcher`: its file, its test and `SkyValueRetrieverTest` (serialization, ruled out).
  All six hold. `isStampingEnabled` kept as owed is right: `GenRuleBase.java:204` has its own
  private method of that name, and the row's reason (`CcCommonTest.java:1037`) was not re-read.
- No guessed value, bent test or corpus-specific shortcut seen in the files read, other than
  what is listed above.

## Not read

- Other reviewers' crates in the range: `blaze_skyframe`, `blaze_exec`, `blaze_remote`,
  `blaze_sky_exec`, `blaze_actions`, `blaze_util`, `blaze_vfs`, `blaze_events`, `blaze_protos`,
  `blaze_optdefs`, `blaze_bzlmod_model`, `blaze_repo_fetch`, `blaze_query`, `blaze_cquery`, and
  the two new scripts.
- In my crates: the marker-only and comment-only hunks beyond the script's check (the script
  showed no changed code line in them); the bodies of `rule_class_unmatched_test.rs`,
  `path_package_locator_test.rs`, `parallel_visitor_test.rs`, `context_guarded_value_test.rs`
  and `lexer_test.rs` beyond names and literals; `crates/blaze_sky_top/src/testing/*` beyond
  markers.
- `third_party/starlark-rust`: no file of it is in the range.
- The `jvm` and starlark-rust rows of `docs/not-ported.md` were read, not checked against the
  Java tests.
- Nothing was run. The oracle was not run.

## Counts

S1: 0. S2: 2 (S2-5, S2-6). S3: 2 (S3-2, S3-3). S4: 2 (S4-1 carried, S4-2). Findings of
re-check 1: 3 closed, 1 open in part.

## Verdict

**PASS**, bound to `d371a8333916556e5be6b32d6aaa07e2168383e0`.

No blocking finding. The blocker of re-check 1 (S1-1) is closed at the three sites Blaze has; the
fourth Java site is behind a ruled-out mode. S2-5, S2-6, S3-2 and the rest of S4-1 each need a
fix or a recorded ruling; none of them changes output on valid input today.
