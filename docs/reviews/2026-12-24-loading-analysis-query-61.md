# Review: loading, analysis, query and options at checkpoint 61

- Reviewer role: read-only reviewer of the loading, analysis, query and options area (the same
  role that wrote `docs/reviews/2026-12-23-loading-analysis-query-59.md`).
- Commit read: `fdc9c48f` (checkpoint 61). Range: `a99b8abe..fdc9c48f`.
- Java: Bazel 9.3.2 at `~/.cache/blaze/src/bazel-9.3.2` (paths below are relative to
  `src/main/java` unless they start with `net/` or name a test).
- Started: Thu Dec 24 01:41:15 AM MST 2026. Written: Thu Dec 24 01:49:11 AM MST 2026 (both from
  `date`; the session was continued from a summary in between, so the reading took longer than
  the two times show).
- Method: `git show fdc9c48f:<path>`, `git diff a99b8abe fdc9c48f -- <paths>`,
  `git grep <pattern> fdc9c48f`; the pinned Java read and grepped by bare method name; records
  named in `docs/decisions.md` by `sha256sum` and their printed lines. No Cargo, Bazel, Blaze,
  oracle or network run; no subagent; no file changed but this one.

## Verdict

**PASS**, bound to `fdc9c48f`.

No blocking finding. A1, A2 and R1 of review 59 are closed in the code. Nothing found in the
range that gives wrong output on valid input, and no unported path under another name that a
valid input reaches without an honest mark.

## Counts

| Rank | Open at fdc9c48f | Blocking | Findings |
|---|---|---|---|
| S1 | 0 | 0 | none |
| S2 | 3 | 0 | T1 (as listed), G3, G4 |
| S3 | 5 | 0 | G1, G2, U1 (changed), C1, D1 (changed) |
| S4 | 4 | 0 | E1 (changed), Q1, L1, K1 |
| Listed, text or order only | 3 | 0 | O1, X1, X2 |
| Closed since review 59 | 7 | | A1, A2, R1, P1, N1, B1, M1 |

## Item 1: the three blocking findings of review 59

### A1: closed

- Java: `ActionGraphDump.dumpSingleAction` throws IllegalStateException for a target that is not
  a rule only at `skyframe/actiongraph/v2/ActionGraphDump.java:164-166`, after the param-file
  step and the filters; `dumpAspect` (`:311`, `:325`) filters on the target's own label and its
  loop over the actions (`:314-316`) runs zero times for an aspect without actions.
- Rust: `crates/blaze_actions/.../action_graph_dump.rs` carries
  `DumpedTarget { label, actual_rule: Option<DumpedRuleTarget> }`; the panic in the
  IllegalStateException form sits at `:286`, after the same steps;
  `crates/blaze_cquery/src/buildtool/aquery_processor.rs` builds the target from
  `configured_target.get_label()`.
- Test: `blaze_only_skyframe_state_dump_of_an_aspect_over_a_file_target_prints`
  (`crates/blaze_query_testing/tests/aquery_parallel_output_test.rs`); its expectation is derived
  from the Java lines it cites (`AspectFunction.java:332-340`,
  `SequencedSkyframeExecutor.java:648-654`), and it says it is not oracle-checked.

### A2: closed

- Java: the handler is closed whether the dump threw or not: the inner try-with-resources at
  `buildtool/AqueryProcessor.java:88-103` inside the catches at `:113-128`, and
  `buildtool/BuildTool.java:814-831`.
- Rust: `aquery_processor.rs:141-155` and `:987-1004`: `let closed = handler.close(); dumped?;
  closed?;`, the dump's failure first, as Java's primary exception.
- Test: `blaze_only_skyframe_state_dump_failure_still_writes_what_close_flushes`; derived from
  `TemplateDict.java:122-154`, `ActionKeyComputer.java:42-46`, `ActionGraphDump.java:283-292`;
  it checks only what the sequential handler makes fixed and says what it does not check.

### R1: closed

The path resolver of a completion is ported at each of Java's places:

| Java | Rust at fdc9c48f |
|---|---|
| `skyframe/SkyframeExecutor.java:468`, `:657-669` PathResolverFactoryImpl | `crates/blaze_sky_exec/src/lib.rs:78-111`, one instance made at `:131-133` |
| `vfs/OutputService.java:248-255` (throws when unsupported) | `skyframe_action_executor.rs:1902`, `:1917-1941` |
| `remote/RemoteOutputService.java:85-89`, `:215-230` | same function: a RemoteActionFileSystem over the important input map, then `create_path_resolver(Some(fs), exec_root)` |
| `actions/CompletionContext.java:53-60` create | `crates/blaze_exec/src/actions/completion_context.rs:80-93` |
| `skyframe/CompletionFunction.java:238-240` (before the root-cause check) | `crates/blaze_sky_exec/src/completion_function.rs:948-953` |
| `actions/ArtifactPathResolver.java:28-123` | `crates/blaze_actions/src/actions/artifact_path_resolver.rs`, read whole, equal |
| `TargetCompleteEvent.java:313`, `:407`; `NamedArtifactGroup.java:79`, `:106` | `crates/blaze_bep/.../target_complete_event.rs:374`, `:511`; `named_artifact_group.rs:289`, `:312` |

A bare-name grep of the Java (`createPathResolverForArtifactValues`, `PathResolverFactory`,
`pathResolver`) finds no caller chain other than CompletionContext.create from
CompletionFunction, and no reader other than the four above plus the fileset arms
(`NamedArtifactGroup.java:86`, `:111`), which have no arm in Blaze's group type (noted there;
filesets are outside Bazel's rules).

**The guard's limit.** The remote guard (`~/.cache/blaze/work/remote-9/answers-2026-12-24-e.md`,
sha256 on disk f30421b8…; 115 of 116 URIs equal three ways) says no probe reads a path through
the resolver itself. That does not leave R1 open: R1 was a missing port, and the port is now in
the tree and reads equal to the Java at every line above. What the limit leaves is a missing
end-to-end check of the Transform arm (`ArtifactPathResolver.java:107-120`), which the unit tests
cover from the Java contract (`blaze_sky_exec/src/lib.rs:267-450`, `aspect_completion_test.rs
:548-600`, `blaze_bep/tests/completion_context_test.rs`, `blaze_actions/tests/
artifact_path_resolver_test.rs`). Listed as an open check, not a finding: an oracle case with a
remote cache whose BEP file URIs are read through the resolver would close it.

Two things beside R1, for the owners (outside this area, not in the range's hunks):
`blaze_sky_exec/src/completion_function.rs` has no counterpart of
`CompletionFunction.java:219-223` (sendNonFatalBugReport on empty root causes) or `:231-234`
(logUnexpected for a non-source artifact); and the private resolver copies
(`blaze_remote merkle_tree_computer.rs:323`, `skyframe_action_executor.rs:4015`, `:4265`) are
known DEDUP rows.

## Item 2: the listed findings of review 59

| Finding | State at fdc9c48f |
|---|---|
| P1 | Fixed: `"Error while expanding template: {e}"` (`AqueryProcessor.java:117-120`), the exception's message from `ActionGraphDump.java:290`. |
| O1 | As listed: `dump_keys` sorted by Debug text (`aquery_processor.rs:568-594`). |
| Q1 | As listed (S4): the test file still reads output with `std::fs`. |
| L1 | As listed (S4). |
| E1 | Changed: the exception now carries a PORT note in `blaze_optdefs rule_visibility.rs`; still S4. |
| D1 | Changed: one port of the thread-count choice (`blaze_sky_loading package_manager.rs:45-54`); `blaze_sky_top/src/skyframe_executor.rs:84` keeps a const 200 for about ten blaze_runtime callers. One value in two places; S3 until those callers read the port. |
| N1 | Fixed: panic in NullPointerException form (`dependency_resolver.rs`, about `:597`), as `skyframe/toolchains/ToolchainException.java:88`; test `blaze_only_null_configuration_throws_a_null_pointer_exception`. |
| T1 | As listed (S2, not blocking): the file is not in the range's diff. |
| U1 | Changed, see item 3 (g). |
| C1 | As listed (S3). |
| B1 | Fixed: bounded cache of 10000 (`rules/cpp/CcToolchainFeatures.java:1225`). |
| M1 | Corrected in decisions (2026-12-23 19:16 (g)). |

## Item 3: what changed in the range against Java

### (a) skyframe_error_processor.rs and skyframe_build_view.rs (13a, 13b, 13c)

Read against `skyframe/SkyframeErrorProcessor.java:775-858`, `:1010`, `:1029`, `:1034`,
`:653-663` and `skyframe/SkyframeBuildView.java:479`, `:547-549`, `:787`, `:813`, `:859`,
`:1080-1082`: the assertions, `logUnexpectedExceptionOrigin`, the bug-report calls and the
keep-edges value match. Bare-name greps confirm the three "no caller" notes
(`setSkyKeyStateReceiver`, `numSourceFilesCheckedBecauseOfMissingDiffs`,
`evaluateSkyKeyForExecutionSetup` only at `IncludeScanningModule.java:290`).

- **G1 (S3, not blocking).** The `logUnexpected` of `SkyframeErrorProcessor.java:631` for an
  analysis exception of an unknown class is skipped with a PORT note (rs about `:1299-1304`);
  list rows 49 and 18; a step is ordered (decisions 2026-12-24 01:27 (6)).
- **G2 (S3, not blocking).** The keep-going warning of `:952-955` is skipped with a PORT note
  above `get_detailed_exit_code_keep_going`; same rows, same step.
- **G3 (S2, not blocking).** `skyframe_error_processor.rs:668`: `unreachable!` for an undetailed
  cause other than ArtifactNestedSetEvalException, where `:1034-1040` handles any cause. Present
  at a99b8abe (`:625`), missed by review 59. The note argues that no other class arrives; I
  could not disprove it by reading. It should become Java's bug-report path when G1 and G2's
  step is made, since the same function is open.
- **X1 (listed, text only).** The bug-report texts print the evaluation result and the aspect
  key in Rust's Debug form where Java prints `toString` (row 48; `aspect_function.rs`,
  `AspectFunction.java:357`, `:765`).

### (b) execution_requirements.rs and the dict readers (dd1, dd2)

A scripted compare of all 31 constants of `actions/ExecutionRequirements.java` against
`crates/blaze_packages/src/execution_requirements.rs`: name, value and cited line equal. The two
constants the note calls unread have only their definition lines at the pin. blaze_actions
re-exports; `path_mappers.rs` and `parameter_file_write_action.rs` use the one port. The older
copy `crates/blaze_exec/src/actions/execution_requirements.rs` remains (row 52, outside this
area).

### (c) ACTION_KEY_UNIQUIFIER (u67)

`blaze_actions action.rs`: read once from the system properties with default "0", forced when
the first action is made, last int of every key: `actions/ActionKeyComputer.java:33-34`, `:56`.
The test takes "the key differs" from record 66591d1b (cases base, uq1).

- **X2 (listed, text only).** The crash text for a value that is not an int is recorded for "x"
  only; the empty and out-of-range forms follow `str::parse` and are not recorded.

### (d) blaze_shell property readers (sh1)

`util/os.rs` (blaze.os, then os.name: `util/OS.java:67-70`), `cpu.rs` (os.arch:
`util/CPU.java:55-56`), `command_builder.rs` (java.io.tmpdir: `shell/CommandBuilder.java
:116-118`): equal. The new tests set the property in a test binary of their own. `os.version`
is S5-C, excluded by the task.

### (e) java_random.rs and digest_map.rs (rn2)

`Random::new_unseeded()` and its use in the DigestMap test as `DigestMapTest.java:89-91`; the
two private copies of the generator in tests (blaze_build_config `consistency_test.rs`,
blaze_actions `file_write_action_test.rs`) are gone in favour of the one port. JDK-following
code: not checkable against the pin; no JDK text is repeated here.

### (f) "the enum-string step (es1)"

In the tree es1 is `crates/blaze_shell/tests/execution_statistics_test.rs` (decisions name it
so; the task text's "enum-string" is not what the step holds). It now uses the in-memory file
system as `ExecutionStatisticsTest.java:39-40`; one test on the local disk was renamed
`blaze_only_…`.

- **K1 (S4).** `negative_time_is_a_negative_java_duration` in that file is a Blaze-only test
  without the `blaze_only_` prefix (older than the range).

### (g) starlark-rust patches 0108 (amendment) and 0109

- `replace` in `methods.rs` follows `net/starlark/java/eval/StringModule.java:355-384` unit by
  unit; values from the oracle record `x5a-record.txt` (sha256 on disk 3ede5f21…, the sum the
  test cites).
- 0109: generated tables of the oracle's JDK for U+0100..U+FFFF; the test compares them with
  blaze_util's tables made by another generator and with four rows of a JDK run
  (`latin1-probe.txt`, sha256 on disk 78619f6c…). The test says "JDK-run checked, not
  Bazel-checked", which is the right label.
- **U1 (S3, changed, not blocking).** `str_type.rs:667-682` (`java_utf16_unpaired`) is an
  unported site that the macro grep cannot see: a `panic!` with `unported!`'s text, because the
  patched crate cannot call the macro. The range added `replace` to its callers: four more rows
  stop there (empty `old`, counts 3, 4, default, -1). It is marked honestly in code, PATCHES.md
  and the test, and root ruled it (decisions: "the one recorded failure site (patch 0108), not a
  new one"; option (A) listed for the user). So the statement "unported sites are zero" holds
  for macro calls (my grep at fdc9c48f finds only comments and upstream starlark-rust's own
  `unimplemented!` in pagable stubs and doc tests) and should read "zero macro calls and one
  site in patch 0108".

### Other changes read

- blaze_query `label_visitor.rs` (lv1, lv2): on the queue-visitor pool as
  `query2/query/LabelVisitor.java:199-327`; equal. The two "no override" claims hold by grep.
- blaze_sky_top `build_tool.rs` and blaze_cquery `commands/mod.rs` (bia):
  `BuildTool.java:943-960`; equal.
- blaze_sky_loading: glob pattern caches (`GlobsFunction.java:73`, `GlobFunction.java:56-59`),
  the ParsingFailedEvent post (`TargetPatternFunction.java:109`); equal.
- blaze_shell `java_process.rs` (env-order, pe2, e0): JDK-following, judged only by its records
  (envorder-record, fefd85fb).
  - **G4 (S2, not blocking).** `java_process.rs:524-537`: the range replaced the ported "none"
    for errno 0 by `unreachable!`. The callers I found all pass the errno of a failed call
    (`:318`, `:495-504`, `:569`, `blaze_runtime runtime.rs:1727` under `Some(errnum)` of a failed
    spawn), and the JDK's zero comes from a helper Blaze does not have, as the note says. The
    function behind it is public (`exec_failed_start_message`), so a later caller can reach it;
    returning the JDK's word costs one line and removes the question. Root ruled the present
    form (decisions 2026-12-23 22:08); I list it, I do not block on it.

## Item 4: unported paths under another name

Searched the range's added lines in the area for `unreachable!`, `panic!`, default values and
error texts on paths Java supports, and for dropped log calls, subscriptions and profiler tasks.
Found: G3 and G4 (`unreachable!`, both with a note whose claim I checked and could not break),
G1 and G2 (dropped log calls, both marked and ordered), U1 (a panic with the macro's text,
marked). The panics in the NullPointerException and IllegalStateException forms (N1, A1,
`create_path_resolver_for_artifact_values`) stand where Java throws. No "left out" note in the
range failed its bare-name grep.

## Item 5: new duplicates

None new. The range removed three (two test generators, the shellEscape copy in
blaze_build_config). Remaining known ones: D1's const, ShellUtils.tokenize twice (rows E4/25),
the exec-side ExecutionRequirements copy (row 52), the private resolver copies (E2).

## Item 6: tests whose expectation comes from Blaze

None found in the range. Every added test in the area either ports a JUnit test, cites the Java
lines its expectation follows and says "not oracle-checked", or cites a record whose sum I
compared where I name it above. T1 (older) is still the one test pinned from Blaze.

## Not read

- `java_bmp_tables.rs` beyond its head (generated; 1115 lines): not compared with a JDK.
- JDK-following code against the JDK (not at the pin; nothing of it is repeated here).
- blaze_rules includescanning (excluded), the three staged steps outside the tree (B-4, the
  important-output-handler step, S5-C), and crates outside the area except where a line above
  names them.
- Records holding a home path were used for counts, names and printed result strings only; the
  guard report's body was not re-derived, only its sum and result lines.
- No test was run; every statement about a test is about its text.
