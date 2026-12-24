# Review: loading, analysis, query and options at checkpoint 59

- Reviewer: read-only review sub-agent (Fable 5.2), asked by root.
- Commit read: `a99b8abe0375a0a1d05b59cd8789b1fba47e604d` (checkpoint 59 = 671045fe plus a99b8abe).
- Range: `678f764df2e380e86332ab05b8c400bf3a7f0cd9..a99b8abe`.
- Java: `~/.cache/blaze/src/bazel-9.3.2` (the pin).
- Clock: review started Wed Dec 23 06:57:59 PM MST 2026; this report written
  Wed Dec 23 07:07:35 PM MST 2026 (both from `date`).
- Method: reading only (`git show`, `git diff`, `git grep` at the commit; the pinned Java; records
  on disk by `sha256sum` and by their printed result lines). No Cargo, no oracle, no Bazel or Blaze
  run, no network, no subagent. Nothing was edited but this file. Every claim about what Blaze does
  at run time is from reading the code, not from a run.

## Verdict

**STOP**, bound to `a99b8abe`. Blocking findings:

1. **A1 (S1)**: aquery's Skyframe-state and after-build dumps crash on an aspect whose base target
   is not a rule, where Java prints.
2. **A2 (S1)**: the same two dumps close the output handler only when the dump succeeded; Java
   closes it in every case.
3. **R1 (S2)**: `PathResolverFactoryImpl.createPathResolverForArtifactValues` is missing; it is
   written as "skipped" for a reason that no longer holds.

A1 and A2 are older than the range (both are in 678f764d). The range touched the code around them
(D3b moved the dump into tasks) and left them. Decisions.md names A2 as owed ("query-6's D step
4"); it is not in the commit. My blocking policy: S1 blocks; an S2 that is an unported path
reachable on valid input blocks; an S2 on a path argued dead does not.

Everything new in the range that I read against Java matched it: the D3b parallel output path, the
enum class names, the protobuf texts, the default thread count's choice, and constraint
enforcement through the accessor.

## Counts

| Rank | Count | Blocking | Findings |
|------|-------|----------|----------|
| S1 | 2 | 2 | A1, A2 |
| S2 | 3 | 1 | R1 (blocking); N1, T1 (not blocking) |
| S3 | 3 | 0 | D1, U1, C1 |
| S4 | 5 | 0 | E1, Q1, B1, L1, M1 |
| Listed, text or order only (user's decision of 2026-12-22) | 2 | 0 | P1, O1 |

## What was read, and what was not

Read whole at the commit: AGENTS.md, PORTING.md, decisions.md entries 2026-12-23 11:49 to 18:14,
the two earlier D3 reports, `aquery_output_handler.rs`, `aquery_processor.rs`,
`aquery_parallel_output_test.rs`.

Read by full diff over the range: the `src/` of blaze_options, blaze_protos, blaze_build_config,
blaze_analysis, blaze_sky_analysis, blaze_query, blaze_query_engine, blaze_cquery, blaze_bep,
blaze_vfs, blaze_events, blaze_cc_features, blaze_cmdline, blaze_actions; of blaze_sky_top:
`skyframe_executor.rs`, `skyframe_build_view.rs`, `analysis_operation_watcher.rs`,
`incremental.rs`, `build_view.rs`, `testing/build_view_test_case.rs`; of blaze_sky_loading: every
file outside `tests/`, and the test diffs listed under "Tests" below; starlark_conformance
`tests/patches.rs`.

Read in part:
- `action_graph_proto_output_formatter_callback.rs` (1528 lines): lines 1 to 1165 and tests 1236
  to 1300.
- blaze_optdefs: every line that is not a `#[java_class]` line by diff; the `#[java_class]` lines
  by a scripted check of each name against the pinned source (item 2).
- In the diffs of blaze_bep, blaze_vfs, blaze_events, blaze_cc_features, blaze_cmdline and
  blaze_actions, comment lines longer than 300 to 400 characters were read up to that width.
- The four new blaze_sky_top tests (`analysis_failure_reporting_test.rs`,
  `toolchain_exception_failure_detail_test.rs`, `rule_context_hashability_test.rs`,
  `build_view_poll_interrupted_status_test.rs`): headers and the source of each expectation, not
  every body line.

blaze_sky_top has twelve changed files in the range (`git diff --stat`): the six source files
above, `tests/mod.rs`, `tests/alias_test.rs` (read whole: one `blaze_only_` test derived from
`ConfiguredTargetAndDataProducer.java:220` and `AliasConfiguredTarget.java:177`, `:236`) and the
four new tests read in part.

Not read: the six small blaze_sky_loading test diffs of five lines or fewer
(`globs_function_test.rs`, `input_file_test.rs`, `output_file_test.rs`, `rule_test.rs`,
`starlark_defined_aspects_loading_test.rs`, `package_loading_test.rs`), and what "Read in part"
leaves out. blaze_config and blaze_starlark have no change in the range.

## Item 1: aquery's parallel output handler (D3b)

The parallel path matches the Java as written: `ActionGraphProtoOutputFormatterCallback.java:49-216`,
`StreamedConsumingOutputHandler.java:43-217`, `PrintTask.java:40-137`, `BaseCache.java:25-75`
against `crates/blaze_cquery/src/aquery/action_graph_proto_output_formatter_callback.rs`
(`run_tasks_with_consumer`, `process_tasks_in_parallel`, `map_execution_failure`, `stop_consumer`,
`add_task_to_queue`, the consumer's `call`, `close`). Java's two end states are ported as written
and carry PORT notes (`:399-410`, `:819-822`, `:844-848`). `MonolithicOutputHandler.close`
(`aquery_output_handler.rs`) matches `MonolithicOutputHandler.java:81-84`, including the JSON
close that drops a failed write (P5 of the re-check is fixed). `processOutput` is called once in
Java (`PostAnalysisQueryProcessor.java:239-241`), so the "called more than once" state check cuts
no Java path. The root-cause helper's differences are declared in PORT notes (`:334-352`).

### A1 (S1, blocking): the aspect dump panics for a non-rule base target

- Blaze: `crates/blaze_cquery/src/buildtool/aquery_processor.rs:612-626` (`dump_aspect_value`)
  calls `dumped_target` (`:827-836`) for every aspect key of the graph, before any action is
  looked at. `dumped_target` panics with "IllegalStateException: not a RuleConfiguredTarget" when
  the base's actual target is not a rule.
- Java: the check is inside `dumpSingleAction` (`ActionGraphDump.java:166`), reached only for an
  action that passed the filters.
- Why it is reachable: Java makes an `AspectValue` without actions for an input file or a
  package group base (`AspectFunction.java:332-340`), and so does Blaze
  (`crates/blaze_sky_analysis/src/aspect_function.rs:301-307`); Blaze's `ConfiguredTarget` has
  `InputFile`, `OutputFile` and `PackageGroup` variants and `get_actual` returns them unchanged.
- Effect: after a build with an aspect over a file or package-group target,
  `aquery --skyframe_state` and `--experimental_aquery_dump_after_build_format` crash in Blaze
  where Bazel prints the graph.
- History: this is P4 of `2026-12-23-aquery-parallel-output-d3.md` ("to verify"), now verified by
  reading. The code is older than the range (`dumped_target` at `:449` in 678f764d). Not run.

### A2 (S1, blocking): the handler is closed only on success

- Blaze: `aquery_processor.rs:141-148`, and the after-build dump, call `close()` only when the
  dump returned without error.
- Java: try-with-resources closes in every case (`AqueryProcessor.java:88`,
  `BuildTool.java:814-818`), which writes the buffered proto tail or the partial JSON container
  before the error is reported.
- Effect: on a failed dump the output file or stream holds less than Bazel's.
- History: P2 of the first D3 report; in 678f764d; decisions.md 2026-12-23 puts P1, P2 and P4 in
  "query-6's D step 4". Not in the commit.

### P1 (listed, text only)

`aquery_processor.rs:159-160` prints "Error while expanding template: " plus the cause's message.
The message Java carries is always "Failed to expand template" (`AqueryProcessor.java:118`,
`ActionGraphDump.java:290`).

### O1 (listed, order only)

`aquery_processor.rs:568-584` (`dump_keys`) sorts the keys by their Debug text; Java iterates the
graph's map. Declared in a PORT note; older than the range.

### Q1 (S4)

`crates/blaze_query_testing/tests/aquery_parallel_output_test.rs` reads the output with
`std::fs::read_to_string(path.get_path_string())`, not through the test's file system. Its two
tests are `blaze_only_` and cite the oracle record `~/.cache/blaze/work/query-6/tp-oracle/textproto.txt`.

### L1 (S4)

`StreamedConsumingOutputHandler` and `PrintTask` are classes of `skyframe/actiongraph/v2` and
`query2/aquery`; both ports sit in blaze_cquery (note at callback.rs `:757-763`). One port each.

## Item 2: enum class names and protobuf descriptor errors

- `reverse_for_starlark`'s text matches `EnumConverter.java:76-81`. The moved markers point at the
  right lines (`EnumConverter.java:32`, `:52`; `BoolOrEnumConverter.java:29`, `:52`;
  `RegexPatternOption.java:32`, `:33`, `:55`).
- My own check of `#[java_class]` at the commit: 72 grep lines, 70 declarations and 2 doc
  placeholders. For each name the outer class's file exists in the pinned source and holds an
  `enum` of the last name, with one exception (E1). This agrees with
  `scripts/check-enum-class-names` as decisions.md reports it (70, 0 not ok) in count.
- Protobuf: `crates/blaze_protos/tests/data/protobuf_descriptor_errors/expected.txt` at the commit
  has sha256 afb9553dd7d92ea9…, the sum decisions.md gives for the record. The three texts in
  `descriptors.rs` agree with the record's lines.
- The new test in `crates/blaze_options/tests/enum_converter_test.rs` is `blaze_only_`, says it is
  not oracle-checked, and derives its text from `EnumConverter.java:78-80` and
  `OptionsParser.java:427`.

### E1 (S4)

`crates/blaze_optdefs/src/command/rule_visibility.rs:8` gives
`com.google.devtools.build.lib.packages.RuleVisibility`, which is not a Java enum. Its option is
converted by the ported `DefaultVisibilityConverter` (`package_options.rs:59`, `:221`), not by
`EnumConverter`, so the name is never printed.

## Item 3: the default thread count in tests; constraint enforcement

- `default_thread_count()` (`crates/blaze_sky_top/src/skyframe_executor.rs:89-96`) matches
  `SkyframeExecutor.java:381-385`; blaze_util's `TestType` matches `TestType.java:38-42`.
- `enforce_constraints(config)` with the new `get_target_environments()`
  (`build_configuration_value.rs`, Java `:975`) matches `TopLevelConstraintSemantics.java:181-184`.

### D1 (S3, and a duplicate): the choice is in one of three places

At the commit only blaze_sky_top's function makes the choice. Still constant 200:
`crates/blaze_sky_loading/src/package_manager.rs:47` (four uses, and
`tests/package_loading_test.rs:449`); blaze_sky_top's own const at `skyframe_executor.rs:84`, kept
with a PORT note for other crates; blaze_runtime at about nine sites;
`crates/blaze_build_config/tests/producer_test_case/mod.rs:34`. Under a test those sites use 200
threads where Java uses 5. Marked honestly; the fix (dtl, one port in blaze_sky_loading) is
approved in decisions.md and not in the commit.

## Item 4: the path-resolver factory

**The "known MISSING" verdict is confirmed.**

- Java: one factory object (`SkyframeExecutor.java:468`, class at `:657-667`), handed to the two
  completors (`:909`, `:917`; `TargetCompletor.java:45-51`, `AspectCompletor.java:43-49`). Its
  one call is in `CompletionContext.create` (`CompletionContext.java:54-60`), which is called only
  from `CompletionFunction.java:238-240`. **There is no other Java caller of the factory.**
- `supportsPathResolverForArtifactValues` is true only for `RemoteOutputService` with its action
  file system (`RemoteOutputService.java:215-217`); it then builds a resolver over a
  `RemoteActionFileSystem` (`:220-230`). The readers of the context's resolver are
  `TargetCompleteEvent.java:313`, `:407` and `NamedArtifactGroup.java:79`, `:86`, `:106`, `:111`.

### R1 (S2, blocking): an unported path under a "skipped" label

- Blaze: `crates/blaze_bep/src/events/completion_context.rs:70-76` always uses the identity
  resolver. `crates/blaze_sky_top/src/skyframe_executor.rs:207` says "PORT: skipped, needs an
  OutputService with supportsPathResolverForArtifactValues (the remote output service, rejected
  loudly)".
- The reason is stale: Blaze has a `RemoteActionFileSystem` and the remote output service path
  (blaze_exec, blaze_buildtool), so the service is no longer rejected and the Java path is live
  with no `unported!` on it.
- Masked today for the one probed case (the bytestream URI of a remote-only output,
  `scripts/remote/gaps-probe bep-minimal`, 2026-12-03). Whether another reader differs I did not
  establish; decisions.md 18:14 (i) hands the look to exec-6.
- Fix: port the factory and its call, or put `unported!` on the branch where the output service
  supports it.

## Item 5: unported paths under another name

Found: A1 (a panic on a Java-supported path), R1 (a stale "skipped"), and the two below.

### N1 (S2, not blocking): a literal "null" where Java would throw

`crates/blaze_sky_analysis/src/dependency_resolver.rs` about `:596-605`: for a null configuration
the message is built with the text "null"; Java would throw a NullPointerException there
(`ToolchainException.java:86-93`, `TargetAndConfiguration.java:57-59`). The owner's comment argues
that the branch cannot be reached; I did not re-derive that. A panic with the Java class name
would be the port.

### T1 (S2, not blocking): a crash text pinned from Blaze

`crates/blaze_sky_loading/src/tests/bzl_load_function_test.rs`,
`blaze_only_test_rule_without_tools_repository_fails`: expects "NullPointerException:
toolsRepository is null". The test's own comment says Java fails otherwise on this path (an
IllegalArgumentException from the label cache, `StarlarkRuleClassFunctions.java:296`). The path
needs a rule class provider without a tools repository, which Bazel never builds
(`BazelRuleClassProvider.java:214`), so it is masked. Declared in the test and in a PORT comment.

### U1 (S3)

Patch 0108 (`crates/starlark_conformance/tests/patches.rs`): with
`--internal_starlark_utf_8_byte_strings=false`, a result that holds an unpaired surrogate fails
with "not ported yet" at one site; 15 expressions in the test. Marked honestly. The other 23 rows
take their values from the oracle record `x3-probe/out/oracle-x3.txt`, whose sha256 on disk
(5da09add…) is the one the test cites.

### C1 (S3)

`skyframe_build_view.rs`: `TransitiveActionLookupKeysCollector.collect` remains a level-by-level
walk in place of Java's named ForkJoinPool (older PORT note). The range added the interrupt path
and the IllegalStateException wrap (`SkyframeExecutor.java:4298-4304`) with `blaze_only_` tests
that say they are not oracle-checked.

### B1 (S4)

`cc_toolchain_features.rs`: the feature-configuration cache is unbounded where Java's has a
maximum size (`CcToolchainFeatures.java:1225`). The note argues memory only.

### M1 (S4, bookkeeping)

decisions.md 12:36 cites sha256 7bd7b1f1363e… for `~/.cache/blaze/work/ea-8/probes/hash/RESULTS.md`;
that is the sum of `RESULTS.md.r2`. The file on disk has d41ac9dc6b9c38bc…, the sum the tests
cite. The record's lines agree with the tests.

### Checked and consistent with Java

`BuildView.update`'s order (`BuildView.java:248-250`); `AnalysisOperationWatcher`'s interrupt
(`:83-91`); `handleDiffs`' abrupt exit (`SkyframeExecutor.java:3925-3938`);
`ExternalFilesHelper.create` (`:80-118`); `ConfigFlagDefinitions.equals/hashCode` (`:137-147`);
`visit_rule`'s panics (`DependencyResolutionHelpers.java:304-305`);
`ToolchainException.getDetailedExitCode` (`:51-61`); `FileTransport`'s `closeNow` and cancel
listener (`FileTransport.java:213`, `:233-239`); `Tool` compared by identity
(`CcToolchainFeatures.java:523` defines no equals; `ActionConfig.equals` at `:733`);
`AqueryTemplateError` keeping the IOException apart from the EvalException
(`ActionGraphDump.java:281`, `:284-290`); `BuildViewTestCase.createConfiguration` (`:458-459`) and
the exec-configuration check (`:672`). The comment rewords I scanned state where the item is
ported or why it is skipped, with cites; I found no new unrecorded fact in them, but I did not
re-derive each "no caller at the pin" claim.

### Tests

- `oracle_repos_test.rs` (267 lines, 9 tests) is deleted with the Blaze-only `OracleRepos` type
  it tested. It ported no Java test. Two of its tests live on in `repository_mapping_test.rs`.
- `param_file_write_action_test.rs`: one test moved to blaze_exec (named in a comment); I did not
  open the target file.
- `native_existing_rules_test.rs`: eight empty `#[ignore]` stubs became comments naming where the
  tests run in blaze_sky_top.
- `cc_toolchain_features_test.rs`: the ignored codec stub became a "not applicable" comment (root's
  ruling of 2026-12-04); three new `blaze_only_` tests derive from Java's equals methods.
- New `blaze_only_` tests in blaze_bep, blaze_actions, blaze_sky_loading derive their expectations
  from cited Java lines; none takes a value from a Blaze run except T1.

## Item 6: duplicates

- `SkyframeExecutor.DEFAULT_THREAD_COUNT`: three ports (blaze_sky_loading `package_manager.rs:47`;
  blaze_sky_top const `:84` and function `:89`). See D1.
- No Java class is ported twice by the range in what I read. `StreamedConsumingOutputHandler` and
  `PrintTask` are single ports in another crate than their package's (L1).
- decisions.md also names two UnixGlob copies and two `LocalFileType` copies; I did not verify
  those.

## Limits of this review

- Nothing was run; A1's reach in Blaze is from reading both sides.
- R1's masked extent is one probe's.
- The uncovered files are listed under "Not read".
