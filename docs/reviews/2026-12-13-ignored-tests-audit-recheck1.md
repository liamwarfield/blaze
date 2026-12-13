# Audit of ignored tests, re-check 1, at b6d5c8b2

Read-only re-check of `docs/reviews/2026-12-13-ignored-tests-audit.md` (STOP at `f9ba85c4` on F-1, F-2, F-3). Commit read: `b6d5c8b2` (code in its parent `38dcd5e6`), with `git show` / `git grep` / `git diff f9ba85c4 b6d5c8b2`, not the working tree. Java: `~/.cache/blaze/src/bazel-9.3.2`. No Cargo, no oracle or Blaze run, no probe. Written 2026-12-13 11:08 MST (from `date`; start time not read).

**Verdict: PASS at b6d5c8b2.** F-1, F-2 and F-3 are closed. One new S2 (N-1, six stale ignore reasons and a stale test-side `unported!` stub), not blocking: the production function is ported and root's ruling of 06:30 already orders the owner to port such tests. Two S4.

## Part 1: the blocking findings

| Id | State | Evidence |
| --- | --- | --- |
| F-1 | repaired | `blaze_sky_loading/src/target_pattern_function.rs:1326-1341`: the `ProcessPackageDirectory` arm builds the exception with a `PackageLoading` / `TRANSIENT_INCONSISTENT_FILESYSTEM_ERROR` detailed exit code and the exception's message, catastrophic = true, as `TargetPatternFunction.java:168-172` with `io/ProcessPackageDirectoryException.java:31-44`. The `InconsistentFilesystem` arm beside it (:1342-1354) got the same repair, as `TargetPatternFunction.java:163` with `cmdline/TargetParsingException.java:51-62`. `get_detailed_exit_code` returns the carried code (`blaze_cmdline/src/target_parsing_exception.rs:104-106`). `TargetPatternsUnknown` is no longer built anywhere in `crates/*/src` outside `blaze_cmdline`'s own definition (grep). The only producer of the variant is :725 (first failed RECURSIVE_PKG lookup), which hands on the exception's message, so the rebuilt code equals `ProcessPackageDirectoryException::get_detailed_exit_code` (`recursive_pkg.rs:65`). Both ignore lines are gone (`action_graph_query_test.rs`, `configured_target_query_semantics_test.rs`, one line each in the diff); the shared body asserts `PackageLoading.Code.TRANSIENT_INCONSISTENT_FILESYSTEM_ERROR` (`tests/common/post_analysis_query_tests.rs:1199-1202`), which fails on the old code. |
| F-2 | closed by Java evidence; the row holds | The row (`docs/not-ported.md:48`) says no Starlark program can tell the storage forms apart. Read against the Java: (a) empty depset: `optimizeField` stores the bare set and `retrieveOptimizedField` returns `Depset.of(Object.class, set)` (StarlarkProvider.java:546-563, :582-585); `Depset.of` returns the order's one shared untyped empty depset for every empty set (Depset.java:161-165), and the only other constructor calls are Depset.java:393/:404 (empty: the same shared instance) and Order.java:120. So a typed empty depset does not exist at the pin, and the hazard the Java comment at :547-560 describes cannot occur; the comment is older than `Depset.of`'s empty case. (b) non-empty: unwrapped only when its element class is the field's predicted one (:565-568) and re-wrapped with that class (:587); equality and hash are the set's (Depset.java:554/:559). (c) `isImmutable` treats an optimised field as immutable (StarlarkInfoWithSchema.java:149); a depset is immutable either way, and the two ported tests (`provider.rs:1544`, `:1562`, Java :535/:559) pin it through hashability. The Java test `schemafulProvider_optimizeField` (StarlarkProviderTest.java:453-473) asserts only `isSameInstanceAs` on the stored object. My earlier report already said "no output difference found by reading"; the finding was the missing ruling, which now exists (decisions 2026-12-13 07:55, the row). The two remaining ignores are true: `provider.rs:1508` (storage form, this row) and `:1582` (`unsafeOptimizeMemoryLayout`, ruled `jvm` 2026-12-04, no `unsafe_optimize_memory_layout` in crates). The oracle note `~/.cache/blaze/work/server-5/empty-depset-oracle.txt` was read (4 lines, rc=0), not re-run. |
| F-3 | repaired | The record is `blaze_bep/src/buildeventstream/build_event_service_upload_complete_event.rs:11` (Java record, :20). It is constructed at one place, `blaze_runtime/src/commands/bep.rs:1418`, in `wait_for_build_event_transports_to_close`, after the wait and on every way out of it (success, cancelled, timeout, failed close), as the try-with-resources profiler of `BuildEventServiceModule.java:550-558` closes before the catch blocks. Production posts it to the event bus: `close_bep_transports` passes `&|event| self.post(Arc::new(event))` (:2416-2441). The force-shutdown path does not post, as in Java (:476-496 does not go through the waiting method). The old `// PORT:` line and the ignore reason are gone (grep for "not posted" and "no subscriber" in the file: none); the new test `test_after_command_wait_for_upload_complete_posts_event` (:3684) expects one event with a positive duration, as the Java test's listener. |

## Part 2: `whole_dict_readers_test.rs`

Not a weakened check as used; one S4 on the rule's shape.

- I ran the scanner's rules by script over the commit's sources (65 reader lines). Exactly one reader passes by `records_in_block`: `blaze_starlark/src/type_checker.rs:465` `type_of`. It is right: Java `Dict.getStarlarkType` (Dict.java:147-155) calls `isEmpty()` (records nothing) and, only for a non-empty dict, `keySet()` (records every key, Dict.java:822-825); the Rust records in the non-empty branch only (:471). Under the old rule this site would have needed an allow-list row saying it need not record, which would have been false. The two new rows each cover one reader (`attr_module.rs:625`, `debug_print.rs:264`).
- Can a reader now escape that Java would record? In principle yes: a reader line ending in `{` whose block mentions the call anywhere (a nested branch, or after an early return) passes even if the dict is iterated on a path that does not record. The old rule has the same looseness (any mention of the call between the `fn` line and the reader passes, whatever branch or dict it concerns), so the new rule adds no new kind of escape, and no site at the commit uses it. **S4** (P2-1): the comment on the rule should say it is textual, and the next site that relies on it should be read by a reviewer.
- Allow-list row `attr_module.rs starlark_data_of`: true. Its one outside caller is `allowed_value` (:401, the elements of `values = [...]`); every `attr.*` function begins with `checkContext` -> `BzlInitThreadContext.fromOrFail` (StarlarkAttrModule.java:108-114, :674 and the others), so it cannot run in a rule implementation, where `ctx.var` exists.
- Allow-list row `debug_print.rs repo_file_value_to_string`: true. It prints `RepoFileValue.packageArgsMap`, the kwargs of `repo()` in REPO.bazel (RepoFileValue.java:29); the sibling file `repo_file.rs` is listed for the same reason.

## Part 3: counts (git grep -c, summed, under `crates/`)

| | f9ba85c4 | b6d5c8b2 |
| --- | ---: | ---: |
| `#[ignore` lines | 922 (917 ignored tests) | 771 (179 lines removed, 28 added) |
| `unported!(` | 91 | 59 |
| `unimplemented!(` | 112 | 112 |

The line count includes doc comments and `DESIGN.md` lines as in the earlier report (10 of the 922); the tests behind the 771 lines were not re-classified.

Sample of reasons added or changed since `f9ba85c4` (15 of the 28 added lines):

| Site | Reason (start) | True at the commit? |
| --- | --- | --- |
| `blaze_packages/src/starlark_defs/provider.rs:1508` | not applicable (storage form) | yes (F-2) |
| `blaze_protos/tests/text_format_test.rs:2529` | no Bazel caller: ExtensionRegistry in text parsing | yes: no `ExtensionRegistry` other than the empty one, no `ParseInfoTree`, no `setAllowUnknown*` under `src/main/java/com/google/devtools` (grep); row `docs/not-ported.md:50` |
| `blaze_protos/tests/text_format_test.rs:3154` | no Bazel caller: logging of allow-unknown parsing | yes (same grep) |
| `blaze_protos/tests/text_format_test.rs:3701` | no Bazel caller: TextFormatParseInfoTree | yes (same grep) |
| `blaze_query_testing/tests/target_utils_test.rs:190` (and :215, :244, :269, :290, :314) | needs TargetUtils.getFilteredExecutionInfo public (pub(crate) in blaze_analysis …; sent to root) | **no, stale: N-1** |
| `blaze_sky_top/src/tests/aspect_test.rs:774` | needs ActionsTestUtil.NullAction a blaze_sky_top test can register | yes: `struct NullAction` only in `blaze_buildtool/tests/ui_event_handler_test.rs:329` |
| `blaze_sky_top/src/tests/config_feature_flag_test.rs:220` | needs the rule context of a prerequisite in its own configuration | yes: `with_rule_context_eval` takes a label only (`build_view_test_case.rs:909`) |
| `blaze_sky_top/src/tests/java_configured_targets_test.rs:28` | not ported yet: java_binary analysis through @rules_java | honest "not written" (S3); body empty; the fixture was not checked |
| `blaze_sky_top/src/tests/starlark_aspect_attr_aspects_function_test.rs:566` | the late-bound resolver by name has no entry for TestFragment | yes: `late_bound_defaults.rs` `resolve` has the native arms and `TestAspects.PLUGINS_LABEL_LIST` only (:105-130); the cited line :102 has moved a few lines (S4) |
| `blaze_sky_top/src/tests/starlark_defined_aspects_test_2.rs:2703` | StarlarkNativeAspect as a Starlark value is not ported | yes: `blaze_packages/src/starlark_defs/aspect.rs:847` (earlier report had this test as STALE; the reason was corrected) |
| `blaze_sky_top/src/tests/starlark_rule_class_functions_test.rs:748` | same blocker | yes (same lines; `aspect_class.rs:18`) |
| `blaze_sky_top/src/tests/starlark_rule_class_functions_analysis_test.rs:1313` | BLAZE GAP (S1, root): computed default called while the BUILD thread runs | yes, and loud: `unported!("StarlarkCallbackHelper.call", …)` at `blaze_packages/src/attribute/computed_default.rs:431` |
| `blaze_sky_top/src/tests/starlark_rule_transition_provider_test.rs:2508` | waits on invalidateFilesUnderPathForTesting in BuildViewTestCase | yes: only `invalidate_packages` (`build_view_test_case.rs:1092`); the function exists for the loading harness only |
| `blaze_skyframe/src/tests/engine_test.rs:321` | stage 0a: no hook injects a refused root worker | reason read; `fork_join_pool.rs add_worker` not re-read (the engine reviewer's area) |

## New findings

| Id | Rank | Finding | Evidence | Fix expected |
| --- | --- | --- | --- | --- |
| N-1 | S2 | Six ignore reasons and the test file's own stub are stale: they say `TargetUtils.getFilteredExecutionInfo` is `pub(crate)` in blaze_analysis and "sent to root", but the commit has it public in blaze_packages | `blaze_packages/src/target/target_utils.rs:322` `pub fn get_filtered_execution_info` (Java TargetUtils.java:285); `blaze_query_testing/tests/target_utils_test.rs:141-164` still defines a local function of that name that calls `unported!`, and :190, :215, :244, :269, :290, :314 ignore the six `testFilteredExecutionInfo*` tests on it. So the ported function has no running test of its own at the commit, and one of the 59 `unported!(` sites is a test stub for something that is ported | the local stub replaced by a call to the blaze_packages function, the six ignores removed, the tests run (the working tree shows the file modified; not read) |
| P2-1 | S4 | `records_in_block` is textual (see Part 2) | `whole_dict_readers_test.rs:231-248` | a sentence in its comment |
| F1-a | S4 | The F-1 arm rebuilds the exit code from the message instead of carrying the exception; equal today because the variant has one producer | `target_pattern_function.rs:725`, :1333 | the variant carries the `ProcessPackageDirectoryException` |

## Not read

The other 13 added ignore lines; every unchanged ignore reason (no re-audit of the 185 STALE of the earlier report: how many are left was not counted); `prepare_deps.rs:848-864` and `blaze_cquery/src/post_analysis_query_environment.rs:1809` (other consumers of the same variant, ports of other Java classes, not part of F-1); the profiler helper `logged_and_custom_receiver`; the working tree.
