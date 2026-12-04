# Audit of the `#[ignore]` tests at checkpoint 56

Auditor (read-only reviewer), 2026-12-04. No Cargo, no Blaze, no Bazel, no server; nothing was
run, so no row below says a test passes. Commit: `2e043e0` (checkpoint 56), `crates/` only.
Java at the pin: `~/.cache/blaze/src/bazel-9.3.2`.

Outputs: this report and the table `~/.cache/blaze/work/ignore-audit/ignored.tsv` (one row per
ignored test: file, line, crate, rust test name, Java test, stated reason, class, unblocker,
tests sharing the unblocker, note). Working files beside it: the scripts `extract.py`,
`macros.py`, `alltests.py`, `classify.py` with `rules.py`, `manual.py`, `unblockers.py`,
`gen_report.py`, `deleted.py`, `deleted2.py` (each prints usage with `help`), and their outputs.
The scripts read `tree/` beside them (`git archive 2e043e0 crates | tar -x -C tree`), which I
deleted after the audit.

## Verdict

**STOP, bound to `2e043e0`**, for three S2 findings (section 6):

- **S2-1** one ignore whose reason is false and blames the Java test for an expectation the
  port mistranscribed (`flag_set_function_test.rs:932`).
- **S2-2** seventeen ignores that hide a behaviour of product code the reason itself says
  differs from Java (list in section 6); none has a ruling in `docs/not-ported.md`.
- **S2-3** at least 114 Java tests of six ported test classes have neither a port, an
  `#[ignore]` placeholder nor a `not_ported.rs` row (section 5), against PORTING.md "never
  deleted"; they are outside every count root keeps.

No S1: I found no ignore that I can show hides wrong output on valid input, with one candidate
I could not decide without running anything (S2-2, the XML reader row).

The other 1,497 rows are honest about being unported. But of all 1,515 rows, 670 (44 %) do not
say what is missing: 396 name a thing that exists at this commit and 274 name nothing.

## How the audit was done, and its limits

- **The count is 1,515 tests, not 1,374.** `git grep '#\[ignore' 2e043e0 -- crates` gives 1,384
  lines: 1,374 attributes in `.rs` files, 5 doc comments, 5 lines of two `DESIGN.md` files.
  Eight of the attributes are inside `macro_rules!` and stand for 149 generated tests
  (`blaze_runtime/tests/starlark_options_parsing_test.rs` 26, `blaze_sky_loading` `file_function_test.rs`
  41, `native_existing_rules_test.rs` 17, `package_function_test.rs` 12, `blaze_buildtool_testing`
  `source_directory_integration_test.rs` 24 and `starlark_repository_integration_test.rs` 7,
  `blaze_analysis` `starlark_rule_configured_target_util.rs` 15, `blaze_skyframe`
  `eager_invalidator_test.rs` 7). The table has one row per ignored test: 1,366 + 149 = 1,515.
  The measure in docs/STATUS.md undercounts by 141 at this commit.
- **Grouping.** 597 distinct reason strings. I read every reason, grouped them with ordered
  rules (`rules.py`, 114 rules; `manual.py`, 13 overrides), and read two or three members and
  the Java only where a group's class was not plain from the reason. I did not read the 1,515
  bodies.
- **`STALE` was checked reason by reason**: every reason that names a missing class, function
  or harness was looked up in the tree; the evidence (file:line) is in section 3 and in the
  note column. `STALE` means only that the *stated* blocker exists. For two large groups I also
  read the Java fixture (`ConvenienceSymlinkTest`, `TestResultAggregatorTest`) and one of them
  turned out to need more (native test rules); the same may hold for other rows of `S-BVTC` and
  `S-BITC`. The owner finds out by writing the test.
- **Duplicates** were found mechanically (`alltests.py`: an ignored test whose name runs
  un-ignored elsewhere) and then checked by file pair; only checked pairs are marked `DUP`.
- **Java test column**: taken from the `// Java:` comment above the test, else from the Java
  class named in the file's header; 158 rows say "not found" (83 of them are protobuf-java
  tests, which are not in the Bazel tree).
- **Working tree**: the note column ends with `wt: still ignored`, `wt: IGNORE GONE` or
  `wt: TEST GONE`, read from the working tree at about 07:30 on 2026-12-04 (1,498 still
  ignored, 5 ignores gone, 12 tests gone from `blaze_skyframe/src/tests/not_ported.rs`). The
  verdict does not depend on it.
- **Class words.** Two uses need saying. `STALE` includes 69 `DUP` rows: placeholders of tests
  that run under the same name in another file or crate (the missing thing exists, and so does
  the test). `REASON-FALSE` includes 272 `UNWRITTEN` rows: reasons of the form "not ported
  yet" that name nothing missing. They are not lies; they are not reasons either (PORTING.md:
  `#[ignore = "needs <what>"]`), and they are the cheapest rows to release.

## 1. Counts

| Class | Tests |
| --- | ---: |
| `HARNESS` | 462 |
| `STALE` | 396 |
| `REASON-FALSE` | 274 |
| `NOT-APPLICABLE` | 170 |
| `RESTART-MODEL` | 106 |
| `PRODUCT` | 103 |
| `NO-REASON` | 0 |
| `UNSURE` | 4 |
| **Total** | **1515** |

### By crate and class

| Crate | Total | HARNESS | STALE | REASON-FALSE | NOT-APPLICABLE | RESTART-MODEL | PRODUCT | UNSURE |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| blaze_sky_top | 299 | 129 | 25 | 138 | 4 |  | 3 |  |
| blaze_packages | 156 | 26 | 37 | 77 | 12 |  | 4 |  |
| blaze_skyframe | 134 |  | 1 | 10 | 11 | 102 | 10 |  |
| blaze_sky_loading | 118 | 32 | 50 | 2 | 2 |  | 32 |  |
| blaze_runtime | 96 | 15 | 45 |  | 30 |  | 6 |  |
| blaze_protos | 84 | 83 |  |  |  |  | 1 |  |
| blaze_exec | 83 | 7 | 58 |  | 3 |  | 15 |  |
| blaze_actions | 53 | 2 | 26 | 10 | 10 |  | 5 |  |
| blaze_repo_rules | 53 | 47 | 1 | 5 |  |  |  |  |
| blaze_query_testing | 51 | 51 |  |  |  |  |  |  |
| blaze_buildtool | 47 | 12 | 35 |  |  |  |  |  |
| blaze_buildtool_testing | 36 | 1 |  | 31 | 1 |  | 3 |  |
| blaze_bzlmod | 34 |  | 30 |  | 3 | 1 |  |  |
| blaze_build_config | 33 | 13 | 11 |  | 7 |  | 2 |  |
| blaze_sky_exec | 33 | 8 | 3 |  | 8 | 3 | 11 |  |
| blaze_optdefs | 30 |  | 19 |  | 7 |  | 2 | 2 |
| blaze_analysis | 28 | 3 | 22 |  | 3 |  |  |  |
| blaze_rules | 26 | 5 | 17 |  |  |  | 3 | 1 |
| blaze_remote | 18 | 2 |  |  | 14 |  | 2 |  |
| blaze_collect | 13 |  |  |  | 13 |  |  |  |
| blaze_repo_fetch | 12 | 2 |  |  | 10 |  |  |  |
| blaze_vfs | 12 |  |  |  | 12 |  |  |  |
| blaze_cquery | 11 | 11 |  |  |  |  |  |  |
| blaze_bzlmod_model | 10 |  | 5 |  | 3 |  | 1 | 1 |
| blaze_shell | 10 | 6 | 2 | 1 | 1 |  |  |  |
| blaze_client | 9 | 4 |  |  | 2 |  | 3 |  |
| blaze_query | 7 |  | 7 |  |  |  |  |  |
| blaze_options | 6 |  |  |  | 6 |  |  |  |
| blaze_cmdline | 4 |  | 1 |  | 3 |  |  |  |
| blaze | 3 | 3 |  |  |  |  |  |  |
| blaze_bep | 2 |  |  |  | 2 |  |  |  |
| blaze_starlarkdebug | 2 |  |  |  | 2 |  |  |  |
| blaze_cc_features | 1 |  |  |  | 1 |  |  |  |
| blaze_events | 1 |  | 1 |  |  |  |  |  |

## 2. Unblockers, ranked by the tests each releases

### 2a. Things to build or port (classes `HARNESS`, `PRODUCT`, `RESTART-MODEL`, and `STALE` rows whose real blocker is a harness piece)

| Rank | Tests | Unblocker | What it is (Java source) | Size | Belongs in | Owner | Crates released |
| ---: | ---: | --- | --- | --- | --- | --- | --- |
| 1 | 161 | `H-TESTRULES` | native test rules and aspects in a test rule class provider: MockRule.define (src/test/java/com/google/devtools/build/lib/analysis/util/MockRule.java), TestAspects (src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java), FeatureFlagSetterRule (src/test/java/com/google/devtools/build/lib/rules/config/FeatureFlagSetterRule.java), MakeVariableTesterRule, and the seam useRuleClassProvider / setRulesAndAspectsAvailableInTests (src/test/java/com/google/devtools/build/lib/testutil/TestRuleClassProvider.java, analysis/util/BuildViewTestCase.java). No Rust counterpart at 2e043e0 (grep finds none of these names in any harness) | large | blaze_sky_top/src/testing (used from blaze_query_testing and blaze_cquery) | Analysis 2 | sky_top 67, query_testing 48, buildtool 31, cquery 11, packages 4 |
| 2 | 106 | `RESTART` | the restarting evaluator: partial reevaluation (SkyKey.supportsPartialReevaluation), Environment.getState (blaze_skyframe/src/environment.rs:459 unported!), dependOnFuture (:467 unported!), external deps, restart on a missing dep. docs/STATUS.md "The largest item left" | large | blaze_skyframe | Incremental I3 | skyframe 102, sky_exec 3, bzlmod 1 |
| 3 | 83 | `H-TESTPROTOS` | the protobuf-java test protos (unittest.proto: proto2_unittest.TestAllTypes and friends, map_unittest.proto; edition-2023 files) compiled into a test descriptor pool. These are protobuf-java TextFormatTest cases, not Bazel tests | medium | blaze_protos/tests | Sweep | protos 83 |
| 4 | 41 | `H-TESTFRAGMENTS` | test-only fragments and options classes registered with the test rule class provider: DummyTestFragment / DummyTestOptions (src/test/java/com/google/devtools/build/lib/analysis/util/DummyTestFragment.java), BuildOptionsTest.DummyTestOptions, FragmentRegistryTest.OptionsA.., AOptions, TestFragmentA/B. Shares the provider seam of H-TESTRULES | medium | blaze_sky_top/src/testing (options classes usable from blaze_build_config tests) | Analysis 2 | sky_top 27, build_config 13, query_testing 1 |
| 5 | 28 | `H-JAVAINFO` | test-side JavaInfo wrappers (src/test/java/com/google/devtools/build/lib/rules/java/JavaInfo.java, JavaCompilationArgsProvider, JavaRuleOutputJarsProvider) and JavaTestUtil.setupPlatform with MockCcSupport.setupCcToolchainConfigForCpu | medium | blaze_sky_top/src/testing | Analysis 2 | sky_top 28 |
| 6 | 18 | `H-REPOCTX` | a fixture running repository_ctx methods with an ExternalContext over a Skyframe environment (src/test/java/com/google/devtools/build/lib/bazel/repository/starlark/StarlarkRepositoryContextTest.java setUpContextForRule) | medium | blaze_repo_rules/tests | Server 2 | repo_rules 18 |
| 7 | 18 | `P-PKGLOADER` | PRODUCT: lib/skyframe/packages/AbstractPackageLoader.java and BazelPackageLoader.java (the standalone package loader) | medium | blaze_sky_loading | Rewinding / configuration | sky_loading 18 |
| 8 | 15 | `H-RULESCC` | an @rules_cc repository in the scratch workspace of PackageLoadingTestCase (blaze_sky_loading/src/tests/package_loading_test_case.rs); the tests of blaze_packages that need it are written in blaze_sky_loading | small | blaze_sky_loading | Rewinding / configuration | packages 13, sky_loading 2 |
| 9 | 15 | `H-TESTSAVE` | the test-only .bzl toplevel test.save (TestStarlarkBuiltin of src/test/java/com/google/devtools/build/lib/packages/NativeExistingRulesTest.java) added to the rule class provider of PackageLoadingTestCase | small | blaze_sky_loading | Rewinding / configuration | sky_loading 15 |
| 10 | 12 | `H-TESTRUNNERACTION` | a TestRunnerAction test double (Java mocks it in src/test/java/com/google/devtools/build/lib/runtime/TestResultAggregatorTest.java) | small | blaze_buildtool/tests | Execution 3 | buildtool 12 |
| 11 | 11 | `H-TAGCLASS` | Attribute builders for tag classes (attr(..).build()) with a frozen-heap fixture, and a ModuleExtension fixture (src/test/java/com/google/devtools/build/lib/bazel/bzlmod/TypeCheckedTagTest.java, StarlarkBazelModuleTest.java) | small | blaze_repo_rules/tests | Server 2 | repo_rules 11 |
| 12 | 11 | `H-CMDENV` | a CommandEnvironment / BlazeRuntime fixture outside the dispatcher (BlazeRuntimeWrapper of src/test/java/com/google/devtools/build/lib/buildtool/util). Partly there: BuildIntegrationTestCase::get_runtime, on_before_command, new_with_modules (blaze_buildtool_testing/src/lib.rs:249,411,565) | medium | blaze_buildtool_testing | Sweep (crate not in the table) with Server 2 for blaze_runtime | runtime 11 |
| 13 | 10 | `H-REPOSKY` | a Skyframe evaluator with FILE and DIRECTORY_LISTING over a scratch directory; blaze_sky_loading::test_util::TestSetup (test_util.rs:180) is such a fixture and blaze_repo_rules already depends on blaze_sky_loading | small | blaze_repo_rules/tests | Server 2 | repo_rules 10 |
| 14 | 9 | `H-CPUSPENDER` | the spend_cpu_time test binary (src/test/shell/integration/spend_cpu_time.cc, SpawnRunnerTestUtil.copyCpuTimeSpenderIntoPath) built for the tests | small | blaze_exec/tests (the blaze_shell cases move there: the builders are in blaze_exec) | Debugger fixer | shell 6, exec 3 |
| 15 | 9 | `P-GENROOTS` | PRODUCT: generated traversal roots (TraversalRequest.isRootGenerated true; RecursiveFilesystemTraversalFunction.java:338,595) | small | blaze_sky_exec | Execution 3 | sky_exec 9 |
| 16 | 8 | `H-BAZELEVAL` | BazelEvaluationTestCase pieces for direct evaluation: select() with a BazelModuleContext and repository mapping, ev.update of a native value (src/test/java/com/google/devtools/build/lib/starlark/util/BazelEvaluationTestCase.java) | small | blaze_packages tests | Server 2 | packages 6, sky_top 2 |
| 17 | 8 | `H-REPOBZLMOD` | a Bzlmod + BZL_LOAD fixture with a fake registry for the repository functions; FakeRegistry exists twice (blaze_bzlmod/tests/skyframe_common/mod.rs:145, blaze_sky_top/src/testing/fake_registry.rs) | medium | blaze_repo_rules/tests | Server 2 | repo_rules 8 |
| 18 | 8 | `H-PLTC-SEAMS` | seams of PackageLoadingTestCase / SkyframeExecutor for tests: a PackageValidator hook, a kept evaluator (getDoneSkyValueForIntrospection, change pruning), getPackageProgressReceiver | medium | blaze_sky_loading | Rewinding / configuration | sky_loading 8 |
| 19 | 7 | `P-MULTIBUILDER` | PRODUCT: TreeArtifactValue.MultiBuilder (lib/skyframe/TreeArtifactValue.java) and archived tree artifacts | small | blaze_exec | Debugger fixer | exec 7 |
| 20 | 5 | `H-BVTC-EXTRA` | BuildViewTestCase exists; the extra piece named in the reason (a Skyframe environment for input discovery, a mock IncludeScannerSupplier) is not checked | small | blaze_sky_top/src/testing | Analysis 2 | rules 5 |
| 21 | 5 | `reduceForSerialization` | PRODUCT: Target.reduceForSerialization / ReducedTargetData (packages/Target.java, PackageGroup.java:175, EnvironmentGroup.java:329) | small | blaze_packages | Server 2 | sky_loading 5 |
| 22 | 5 | `H-INMEMFS` | InMemoryFileSystem features Java tests use: manual clock, fast digests, stat recording (src/main/java/.../vfs/inmemoryfs) | medium | blaze_vfs::testing | Sweep | sky_loading 5 |
| 23 | 4 | `afterWrite` | an AbstractFileWriteAction subclass overriding afterWrite (test double of FileWriteActionTestCase) | small | blaze_exec/tests | Debugger fixer | actions 2, exec 2 |
| 24 | 4 | `P-FILESET` | PRODUCT: fileset expansion in Artifact/ActionInput tests | small | blaze_actions | Debugger fixer | actions 4 |
| 25 | 4 | `P-MACHINELOAD` | PRODUCT: actions/MachineLoadProvider.java and ResourceManager CPU-load scheduling | small | blaze_exec | Debugger fixer | exec 4 |
| 26 | 3 | `P-PROJECT` | PRODUCT: PROJECT.scl project files (BuildTool.buildTargets, lib/skyframe/ProjectFunction) | medium | blaze_sky_top | Analysis 2 | buildtool_testing 3 |
| 27 | 3 | `P-CPPFILETYPES` | PRODUCT: rules/cpp/CppFileTypes.java constants OBJECT_FILE, PIC_OBJECT_FILE, RUST_RLIB, SHARED_LIBRARY | small | blaze_rules | Query | rules 3 |

Single-test and small unblockers not in the table above (`H-SINGLE`, `P-SINGLE`: one reason each; the reason is the unblocker):

| Tests | Class | Crate | Stated reason (the unblocker) | Rows |
| ---: | --- | --- | --- | --- |

### 2b. No harness or port to build: tests released by writing, moving or running them, or by the fix the reason names

| Tests | Group | What to do | Size | Where | Owner | Crates |
| ---: | --- | --- | --- | --- | --- | --- |
| 272 | `UNWRITTEN` | none: nothing is named as missing; the test body is to be written (see note for where) | per test: small | the crate named in the note | the crate owner | sky_top 137, packages 77, buildtool_testing 31, actions 10, skyframe 10, repo_rules 5, sky_loading 2 |
| 113 | `S-BVTC` | none missing: BuildViewTestCase exists (blaze_sky_top/src/testing/build_view_test_case.rs); write the test in blaze_sky_top/src/tests | per test: small | blaze_sky_top | Analysis 2 | runtime 26, packages 24, rules 17, analysis 16, actions 13, build_config 11, sky_loading 4, exec 2 |
| 69 | `DUP` | none: the test already runs elsewhere (see note); delete the placeholder or point it at the running test | small | - | the crate owner | bzlmod 30, optdefs 13, packages 10, actions 6, analysis 6, exec 2, repo_rules 1, sky_top 1 |
| 33 | `S-RUNFILES` | none missing: Runfiles, RunfilesSupport, RunfilesTreeImpl (blaze_actions) and SpawnInputExpander (blaze_exec) exist; write the 33 bodies | medium | blaze_exec/tests | Debugger fixer | exec 33 |
| 32 | `S-INCREMENTAL` | none missing in the engine: incremental evaluation and the differencer exist (blaze_skyframe/src/differencer.rs); the file's harness must keep one evaluator across edits | medium | blaze_sky_loading | Rewinding / configuration | sky_loading 32 |
| 21 | `S-BITC` | none missing: BuildIntegrationTestCase exists (blaze_buildtool_testing/src/lib.rs:242); write the test in blaze_buildtool_testing/tests | per test: small | blaze_buildtool_testing | Execution 3 (blaze_buildtool cases), Server 2 (blaze_runtime cases) | runtime 18, buildtool 3 |
| 17 | `KNOWN-DIFF` | a behaviour of Blaze that differs from Java, stated by the reason itself; the fix is in product code (see reason) | per row | the crate of the row | the crate owner | skyframe 7, exec 3, remote 2, sky_loading 2, build_config 1, bzlmod_model 1, runtime 1 |
| 13 | `S-PLTC` | none missing: PackageLoadingTestCase and TestSetup exist in blaze_sky_loading | small | blaze_sky_loading | Rewinding / configuration | query 7, packages 3, sky_loading 3 |
| 12 | `S-TREEBUILDER` | none missing: TreeArtifactValue::build and visit_tree exist (blaze_exec/src/actions/input_metadata_provider.rs:143,233) | small | blaze_exec/tests | Debugger fixer | exec 12 |
| 11 | `S-FAULTFS` | none missing as stated: a fault-injecting file system exists (blaze_vfs::testing::FaultInjectingFileSystem through Scratch::with_file_system) | small | blaze_sky_loading | Rewinding / configuration | sky_loading 11 |
| 10 | `S-SINGLE` | none missing: the thing named exists (see note); write or run the test | small | see note | the crate owner | exec 4, buildtool 1, cmdline 1, events 1, runtime 1, sky_top 1, skyframe 1 |
| 10 | `S-GAP` | none: the unported site the reason names is ported; the tests have bodies and should be run by the owner | small | blaze_sky_top | Analysis 2 | sky_top 10 |
| 8 | `H-MANUAL` | none: a deliberate manual test with an outside fixture (a server, a remote worker, a recording); root runs it with --ignored | - | - | root | client 4, blaze 3, sky_loading 1 |
| 7 | `S-MOVE-RULES` | none missing: the thing named exists (see note); write or run the test | small | blaze_rules | Query | actions 7 |
| 6 | `S-ACTIONTEMPLATE` | none missing: the thing named exists (see note); write or run the test | small | blaze_sky_top/tests, blaze_sky_exec/tests | Analysis 2, Execution 3 | sky_exec 3, sky_top 3 |
| 6 | `S-ASPECTS` | none missing: the thing named exists (see note); write or run the test | small | blaze_sky_top | Analysis 2 | sky_top 6 |
| 5 | `S-MODULEFILE` | none missing: the thing named exists (see note); write or run the test | small | blaze_bzlmod/tests | Server 2 | bzlmod_model 5 |
| 5 | `S-PATHMAPPER` | none missing: the thing named exists (see note); write or run the test | small | blaze_exec/tests | Debugger fixer | exec 5 |
| 5 | `KNOWN-TEXT` | message or repr text of starlark-rust or the regex crate differs from Java; "text, for the end" (ruling 2026-12-03) | per row | blaze_starlark patches | interpreter patches | packages 2, sky_loading 2, optdefs 1 |
| 4 | `S-SHELLESCAPE` | none missing: the thing named exists (see note); write or run the test | small | blaze_runtime | Server 2 | optdefs 4 |
| 2 | `S-SEMANTICS` | none missing: the thing named exists (see note); write or run the test | small | blaze_build_config | Rewinding / configuration | optdefs 2 |
| 2 | `S-SANDBOXBUILDERS` | none missing: the thing named exists (see note); write or run the test | small | blaze_exec/tests | Debugger fixer | shell 2 |
| 1 | `SLOW` | see section 3 | small | - | the crate owner | shell 1 |
| 1 | `MISTRANSCRIBED` | see section 3 | small | - | the crate owner | sky_top 1 |

### 2c. Shared between crates: build once

- **`H-TESTRULES` and `H-TESTFRAGMENTS` (202 tests in blaze_sky_top, blaze_query_testing,
  blaze_buildtool, blaze_cquery, blaze_build_config, blaze_packages).** One seam under both: a
  `ConfiguredRuleClassProvider` builder for tests that accepts extra native rules, native
  aspects, fragments and options classes (Java `TestRuleClassProvider.addStandardRules` plus
  `BuildViewTestCase.useRuleClassProvider` / `setRulesAndAspectsAvailableInTests`, and
  `SkyframeQueryHelper.useRuleClassProvider` for the query tests). It belongs in
  `blaze_sky_top/src/testing` (Analysis 2), where `BuildViewTestCase` is; `MockRule`, the
  `TestAspects` rules and `DummyTestFragment` are then written once on it. blaze_query_testing
  (49 tests), blaze_cquery (11) and blaze_buildtool's `ConvenienceSymlinkTest` (31, through a
  `BlazeModule` on `BuildIntegrationTestCase::new_with_modules`) take it from there. This is the
  largest real unblocker and nothing of it exists: no harness at `2e043e0` contains the names
  `MockRule`, `TestAspects`, `DummyTestFragment` or `use_rule_class_provider`.
- **`BuildViewTestCase` (`S-BVTC`, 113 tests in eight crates below blaze_sky_top).**
  Already built once, in `blaze_sky_top/src/testing`. The rows say "needs analysis" in
  blaze_analysis, blaze_packages, blaze_rules, blaze_build_config, blaze_actions, blaze_exec,
  blaze_runtime, blaze_sky_loading. Those crates are below blaze_sky_top, so the tests are
  written in `blaze_sky_top/src/tests` by Analysis 2, or by the crate's owner with root's
  leave to add a file there; the placeholders then go.
- **`BuildIntegrationTestCase` (`S-BITC` 21, `H-CMDENV` 11).** Built once, in
  blaze_buildtool_testing. That crate is in no thread's row of the brief's table (it falls to
  the sweep thread by the "every crate not named" rule); the tests that wait on it belong to
  Execution 3 (blaze_buildtool) and Server 2 (blaze_runtime). Root should name one owner.
- **`PackageLoadingTestCase` (`S-PLTC` 13, `H-RULESCC` 15, `H-TESTSAVE` 15, `H-PLTC-SEAMS` 8,
  and 9 `UNWRITTEN` rows of blaze_packages that say "belongs on blaze_sky_loading's
  PackageLoadingTestCase").** One harness, in `blaze_sky_loading/src/tests`; blaze_packages
  cannot depend on it, so its 40 rows are written in blaze_sky_loading (Rewinding /
  configuration) although the classes under test are Server 2's.
- **`FakeRegistry`** exists twice (`blaze_bzlmod/tests/skyframe_common/mod.rs:145`,
  `blaze_sky_top/src/testing/fake_registry.rs`); `H-REPOBZLMOD` (8 tests of blaze_repo_rules)
  should use one of them, not a third.
- **`H-CPUSPENDER`** (9 tests in blaze_shell and blaze_exec): one built `spend_cpu_time`
  binary, in blaze_exec's tests, where the command line builders are.

### 2d. Order that removes most for least

1. Delete or redirect the 69 `DUP` placeholders (an hour; no test is lost, each runs elsewhere).
2. Run the 10 `S-GAP` tests and the other `STALE` tests that have bodies; correct the reasons
   of those that still fail.
3. Write the 272 `UNWRITTEN` bodies (the 129 of `StarlarkRuleImplementationFunctionsTest` and
   the 77 of blaze_packages are mechanical ports onto harnesses that already run their
   neighbours) and the `STALE` groups with empty bodies (`S-BVTC` 113, `S-RUNFILES` 33,
   `S-INCREMENTAL` 32, `S-BITC` 21, `S-PLTC` 13, `S-TREEBUILDER` 12, `S-FAULTFS` 11).
4. Build the test rule class provider (`H-TESTRULES` + `H-TESTFRAGMENTS`, 202).
5. Root rules on the 170 `NOT-APPLICABLE` proposals (section 4).
6. The restart model (106) comes with the evaluator work already planned.
7. `H-TESTPROTOS` (83) last: the tests are protobuf-java's, not Bazel's, and the printer and
   parser are already held to Bazel's bytes by the oracle goldens of the same file.

## 3. The `STALE`, `REASON-FALSE` and `NO-REASON` rows in full

Each group is one stated reason; under it every row as `file`: line `test`. A row whose ignore or test is gone in the working tree says so.

### 3a. `STALE` (396): the thing the reason says is missing exists at `2e043e0`. None was run by me: each should be run or written by the owner

**33 × `S-RUNFILES`**: "needs Runfiles, RunfilesSupport.RunfilesTreeImpl and SpawnInputExpander"
  
Evidence / note: exist: blaze_actions/src/analysis/runfiles.rs:384 Runfiles, runfiles_support.rs:119 RunfilesTreeImpl, :298 RunfilesSupport; blaze_exec/src/exec/spawn_input_expander.rs (its runfiles tests run in tests/spawn_input_expander_test.rs)
- `blaze_exec/tests/spawn_log_compact_test.rs`: 227 `test_runfiles_tree_reused_for_tool`, 357 `test_runfiles_file_input`, 361 `test_tool_in_runfiles_tree`, 365 `test_runfiles_directory_input`, 369 `test_runfiles_empty_input`, 373 `test_runfiles_mixed_roots`, 377 `test_runfiles_external_only`, 381 `test_runfiles_files_collide`, 385 `test_runfiles_files_and_symlinks_collide`, 389 `test_runfiles_file_and_root_symlink_collide`, 393 `test_runfiles_cross_type_collision`, 397 `test_runfiles_post_order_collision`, 401 `test_runfiles_artifact_post_order_collision_with_duplicate`, 405 `test_runfiles_symlink_post_order_collision_with_semantic_duplicate`, 409 `test_runfiles_symlink_post_order_collision_with_equal_duplicate`, 413 `test_runfiles_symlink_targets`, 417 `test_runfile_symlink_file_with_directory_contents`
- `blaze_exec/tests/spawn_log_expanded_test.rs`: 94 `test_runfiles_file_input`, 98 `test_tool_in_runfiles_tree`, 102 `test_runfiles_directory_input`, 106 `test_runfiles_empty_input`, 110 `test_runfiles_mixed_roots`, 114 `test_runfiles_external_only`, 118 `test_runfiles_files_collide`, 122 `test_runfiles_files_and_symlinks_collide`, 126 `test_runfiles_file_and_root_symlink_collide`, 130 `test_runfiles_cross_type_collision`, 134 `test_runfiles_post_order_collision`, 138 `test_runfiles_artifact_post_order_collision_with_duplicate`, 142 `test_runfiles_symlink_post_order_collision_with_semantic_duplicate`, 146 `test_runfiles_symlink_post_order_collision_with_equal_duplicate`, 150 `test_runfiles_symlink_targets`, 154 `test_runfile_symlink_file_with_directory_contents`

**31 × `H-TESTRULES`**: "needs BuildIntegrationTestCase (in-process build driver)"
  
Evidence / note: the stated blocker exists (BuildIntegrationTestCase: blaze_buildtool_testing/src/lib.rs:242), but the Java class registers MockRule rules and a test fragment through a BlazeModule (ConvenienceSymlinkTest.java:67 PathTestOptions, :85 PathTestConfiguration, :191 PathTestRulesModule, :207-230 MockRule.define): the real unblocker is the native test rules
- `blaze_buildtool/tests/convenience_symlink_test.rs`: 7 `sanity_check_files_have_null_configurations`, 11 `sanity_check_output_directory`, 15 `building_nothing_unsets_symlinks`, 19 `building_only_targets_with_null_configurations_unsets_symlinks`, 23 `building_targets_with_different_output_directories_unsets_symlinks_if_none_are_top_level`, 27 `building_targets_with_different_output_directories_sets_symlinks_if_any_are_top_level`, 31 `building_targets_with_same_configuration_sets_symlinks`, 35 `building_same_configuration_targets_with_different_configuration_deps_sets_symlinks`, 39 `different_configuration_same_output_directory_sets_symlinks`, 43 `null_configuration_with_other_matching_output_dir_sets_symlinks`, 47 `setting_symlinks_replaces_symlinks_already_present`, 51 `setting_symlinks_creates_symlinks_if_not_already_present`, 55 `genfiles_link_omitted_with_incompatible_flag`, 59 `genfiles_link_present_without_incompatible_flag`, 63 `setting_symlinks_does_not_replace_normal_files_already_present`, 67 `setting_symlinks_does_not_replace_directories_already_present`, 71 `setting_symlinks_replaces_symlinks_even_if_not_pointing_inside_exec_root`, 75 `setting_symlinks_creates_directories_if_needed`, 79 `setting_symlinks_does_nothing_when_parent_exists_and_is_not_a_directory`, 83 `setting_symlinks_uses_existing_or_populated_parent_directory_as_normal`, 87 `setting_symlinks_ignores_symlinks_with_different_prefix`, 91 `unsetting_symlinks_removes_configuration_symlinks_if_already_present`, 95 `unsetting_symlinks_succeeds_if_not_already_present`, 99 `unsetting_symlinks_does_not_remove_normal_files_already_present`, 103 `unsetting_symlinks_does_not_remove_directories_already_present`, 107 `unsetting_symlinks_removes_symlinks_even_if_not_pointing_inside_exec_root`, 111 `unsetting_symlinks_ignores_symlinks_with_different_prefix`, 115 `symlink_prefix_special_no_create_value_does_not_create_or_delete_symlinks`, 119 `convenience_symlinks_ignore_leave_symlinks_untouched`, 123 `convenience_symlinks_normal_create_symlinks`, 127 `convenience_symlinks_clean_deletes_and_does_not_create_symlinks`

**30 × `S-INCREMENTAL`**: "needs incremental re-evaluation (differencer)"
  
Evidence / note: incremental evaluation exists: blaze_skyframe/src/differencer.rs (RecordingDifferencer), used by blaze_sky_top/src/skyframe_executor.rs; the harness of this file (a fresh evaluator per lookup) must keep its evaluator
- `blaze_sky_loading/src/tests/file_function_test.rs`: 837 `test_simple_independent_files`, 838 `test_simple_symlink`, 839 `test_transitive_symlink`, 840 `test_file_under_broken_directory_symlink`, 841 `test_file_under_directory_symlink`, 842 `test_symlink_in_directory`, 843 `test_relative_symlink`, 844 `test_double_relative_symlink`, 845 `test_external_relative_symlink`, 846 `test_absolute_symlink`, 847 `test_absolute_symlink_to_external`, 848 `test_symlink_as_ancestor`, 849 `test_symlink_as_ancestor_nested`, 850 `test_two_symlinks_in_ancestors`, 851 `test_broken_symlink`, 852 `test_broken_directory_symlink`, 856 `test_file_modification_digest`, 857 `test_mod_time_vs_digest`, 858 `test_file_deletion`, 859 `test_file_type_change`, 860 `test_symlink_target_change`, 861 `test_symlink_target_contents_change_c_time`, 862 `test_symlink_target_contents_change_digest`, 863 `test_symlink_across_package_roots`, 864 `test_files_outside_root_is_re_evaluated`, 865 `test_files_outside_root_when_external_assumed_non_existent_and_immutable`, 866 `test_absolute_symlinks_to_files_outside_root_when_external_assumed_non_existent_and_immutable`, 867 `test_relative_symlinks_to_files_outside_root_when_external_assumed_non_existent_and_immutable`, 868 `test_absolute_symlinks_back_into_sources_ok_when_external_disallowed`, 876 `test_multiple_levels_of_directory_symlinks_incremental`

**15 × `S-BVTC`**: "needs the analysis pipeline (RuleContext, ConfiguredTargetFunction)"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs (get_configured_target, with_rule_context_eval, use_configuration); the test moves to blaze_sky_top/src/tests. Whether every helper the Java test uses is there: owner
- `blaze_analysis/src/starlark/starlark_rule_configured_target_util.rs`: 1044 `test_struct_returned_from_rule_is_deprecated`, 1045 `test_rule_returns_list_of_providers`, 1046 `test_multiple_conflicting_returned_providers_with_same_key`, 1047 `test_expected_list_of_providers`, 1048 `test_default_info_files_override_executable`, 1049 `test_executable_rule_without_executable`, 1050 `test_executable_from_different_rule`, 1051 `test_both_accesses_outputs_executable_and_provides_different_executable`, 1052 `test_test_rules_have_to_define_runfiles`, 1053 `test_run_environment_info_on_non_executable_rule`, 1054 `test_advertised_provider_not_returned`, 1055 `test_orphan_artifacts_reported`, 1056 `test_tree_artifacts_conflicting_with_files_reported`, 1057 `test_rule_should_return_struct_or_list`, 1058 `test_super_not_called`

**13 × `S-BVTC`**: "needs analysis (createRuleContext: the StarlarkRuleContext of a configured target)"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs (get_configured_target, with_rule_context_eval, use_configuration); the test moves to blaze_sky_top/src/tests. Whether every helper the Java test uses is there: owner
- `blaze_packages/src/starlark_defs/tests_ignored.rs`: 171 `test_starlark_label_and_name`, 226 `test_int_attribute_value_must_be_int32`, 231 `test_integer_concat_truncates`, 241 `test_json_file_encoding`, 336 `test_mandatory_config_parameter_for_executable_labels`, 356 `test_rule_function_returns_none`, 361 `rule_definition_environment_digest_unaffected_by_target_attr_value_change`, 376 `test_attr_with_aspect_requiring_aspects_required_native_aspect_gets_params_from_base_rules`, 426 `extend_rule_with_initializers`, 443 `extend_rule_attribute_additional_aspects`, 500 `extend_rule_toolchains_merged`, 505 `extend_rule_advertised_providers_merged`, 510 `extend_rule_exec_compatible_with_merged`

**12 × `S-TREEBUILDER`**: "needs TreeArtifactValue.Builder (TreeArtifactFactory) and visitTree ports"
  
Evidence / note: exist: blaze_exec/src/actions/input_metadata_provider.rs:143 TreeArtifactValue::build, :233 visit_tree, :123 get_archived_artifact
- `blaze_exec/tests/action_cache_checker_test.rs`: 1623 `save_output_metadata_empty_tree_metadata_saved`, 1627 `save_output_metadata_tree_metadata_remote_file_metadata_loaded`, 1631 `save_output_metadata_tree_metadata_local_file_metadata_loaded`, 1635 `save_output_metadata_tree_metadata_local_archived_artifact_loaded`, 1639 `save_output_metadata_tree_file_expired_tree_metadata_not_loaded`, 1643 `save_output_metadata_archived_representation_expired_tree_metadata_not_loaded`, 1647 `save_output_metadata_toggle_archived_tree_artifacts_not_loaded`, 1651 `save_output_metadata_tree_metadata_with_same_local_file_metadata_cached`, 1655 `save_output_metadata_tree_metadata_with_same_local_archived_artifact_cached`, 1659 `save_output_metadata_trusted_remote_tree_metadata_from_output_store_cached`, 1663 `save_output_metadata_empty_tree_metadata_from_output_store_cached`, 1667 `save_output_metadata_untrusted_remote_tree_metadata_from_output_store_not_cached`

**10 × `DUP`**: "inspects Java values behind ev.lookup (StarlarkProvider key and schema, StructImpl provider and field names, Depset); not ported yet"
  
Evidence / note: a test of the same name runs in blaze_packages/src/starlark_defs/provider.rs (lines 1675-1961); placeholder redundant
- `blaze_packages/src/starlark_defs/tests_ignored.rs`: 276 `declared_providers`, 281 `declared_provider_documentation`, 286 `declared_providers_with_init`, 291 `declared_providers_with_failing_init_raw_constructor_succeeds`, 296 `declared_providers_concat_success`, 301 `declared_providers_with_init_concat_success`, 306 `structs_as_declared_providers_test`, 321 `provider_with_fields`, 326 `provider_with_fields_dict`, 331 `provider_with_fields_optional`

**10 × `DUP`**: "needs ModuleArg.resolveToModuleKeys and the bzlmod dep graph (AugmentedModule)"
  
Evidence / note: ModuleArg.resolve_to_module_keys (blaze_bzlmod/src/modcommand/module_arg.rs:174) and ExtensionArg.resolve_to_extension_id (extension_arg.rs:62) exist; the same tests run in blaze_bzlmod/tests/module_arg_test.rs and extension_arg_test.rs (0 ignored); placeholder redundant
- `blaze_optdefs/src/misc/module_arg.rs`: 410 `resolve_specific_version_good`, 414 `resolve_specific_version_not_found`, 418 `resolve_specific_version_unused`, 422 `resolve_all_versions_good`, 426 `resolve_all_versions_not_found`, 430 `resolve_apparent_repo_name_good`, 434 `resolve_apparent_repo_name_not_found`, 438 `resolve_canonical_repo_name_good`, 442 `resolve_canonical_repo_name_not_found`, 446 `resolve_canonical_repo_name_unused`

**9 × `DUP`**: "not ported yet: asserts override_repo/inject_repo usages built by ModuleFileGlobals"
  
Evidence / note: runs under the same name in the sibling file module_file_globals_test.rs
- `blaze_bzlmod/tests/module_file_function_test.rs`: 1664 `test_override_repo_overriding_repo_doesnt_exist`, 1668 `test_override_repo_duplicate_override`, 1672 `test_override_repo_chain_single_extension`, 1676 `test_override_repo_chain_multiple_extensions`, 1680 `test_override_repo_cycle_single_extension`, 1684 `test_override_repo_cycle_multiple_extensions`, 1688 `test_override_repo_extra_keyword_arguments_literal`, 1692 `test_override_repo_extra_keyword_arguments_non_literal`, 1696 `test_inject_repo_imported`

**8 × `S-BVTC`**: "needs BuildViewTestCase (Starlark rule analysis harness)"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs (get_configured_target, with_rule_context_eval, use_configuration); the test moves to blaze_sky_top/src/tests. Whether every helper the Java test uses is there: owner
- `blaze_rules/src/cpp/cpp_configuration.rs`: 591 `test_minimum_os_version`, 595 `test_null_minimum_os_version`, 599 `test_copts`, 603 `test_cxxopts`, 607 `test_conlyopts`, 611 `test_objcopts`, 615 `test_linkopts`, 619 `test_expanded_api_blocked`

**8 × `S-BVTC`**: "needs analysis"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs (get_configured_target, with_rule_context_eval, use_configuration); the test moves to blaze_sky_top/src/tests. Whether every helper the Java test uses is there: owner
- `blaze_build_config/src/fragments/cpp_configuration.rs`: 917 `test_minimum_os_version`, 921 `test_null_minimum_os_version`, 925 `test_copts`, 929 `test_cxxopts`, 933 `test_conlyopts`, 937 `test_objcopts`, 941 `test_linkopts`, 945 `test_expanded_api_blocked`

**7 × `S-BITC`**: "needs an in-process build (BuildIntegrationTestCase)"
  
Evidence / note: BuildIntegrationTestCase exists: blaze_buildtool_testing/src/lib.rs:242 (ten test files use it); it depends on this crate, so the test moves to blaze_buildtool_testing/tests
- `blaze_runtime/src/commands/bep.rs`: 4037 `test_creates_streamer_for_binary_format_file_transport`, 4041 `test_creates_streamer_for_json_format_file_transport`, 4045 `test_creates_streamer_for_bes_transport`, 4057 `test_creates_streamer_for_grpc_bes_results_url`, 4073 `test_after_command_streamer_is_closed_no_warning`, 4089 `test_creates_streamer_for_all_transports`, 4097 `test_does_not_creates_streamer_without_transports`

**7 × `S-PLTC`**: "needs a package-loading test harness (scratch files + getTarget)"
  
Evidence / note: exists: blaze_sky_loading/src/tests/package_loading_test_case.rs:43 PackageLoadingTestCase and the public blaze_sky_loading::test_util::TestSetup (test_util.rs:180)
- `blaze_query/src/query/output/synthetic_attribute_hash_calculator.rs`: 137 `test_compute_attribute_change_changes_hash`, 141 `test_compute_location_doesnt_change_hash`, 145 `test_compute_serialized_attributes_used_over_available`, 149 `test_compute_extra_data_changes_hash`, 153 `test_compute_package_error_status_changes_hash`, 157 `test_compute_include_attribute_source_aspects_changes_hash`, 161 `test_starlark_rule_env_changes`

**6 × `DUP`**: "getPlatformProto is ported in blaze_exec (needs Spawn)"
  
Evidence / note: the six tests run in blaze_remote/tests/platform_utils_test.rs:78-148 (the reason names blaze_exec; the tests are in blaze_remote); placeholder redundant
- `blaze_analysis/src/platform/platform_utils.rs`: 80 `test_parse_platform_legacy_options`, 85 `test_parse_platform_sorts_properties`, 90 `test_parse_platform_handles_null`, 95 `test_parse_platform_sorts_properties_exec_properties`, 100 `get_platform_proto_merge_target_exec_properties_with_platform`, 105 `get_platform_proto_target_exec_properties_conflict_with_platform_override`

**6 × `S-ASPECTS`**: "needs aspects (attr.label(aspects = [...]); the aspects wave ports them)"
  
Evidence / note: aspects are ported: blaze_sky_top/src/tests/aspect_test.rs and starlark_defined_aspects_test*.rs run attr.label(aspects=[...]) cases on BuildViewTestCase
- `blaze_sky_top/src/tests/visibility_test.rs`: 236 `test_implicit_dependency_same_package_as_definition_visible`, 241 `test_aspect_implicit_dependency_checked_at_definition_visible`, 246 `test_aspect_implicit_dependency_checked_at_definition_visible_with_name_collision`, 251 `test_aspect_implicit_dependency_checked_at_definition_outer_aspect_tool_not_visible`, 256 `test_aspect_implicit_dependency_checked_at_definition_inner_aspect_tool_not_visible`, 261 `test_aspect_implicit_dependency_checked_at_definition_rule_tool_not_visible`

**6 × `S-BVTC`**: "needs analysis (getConfiguredTarget and the providers or actions of the configured target)"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs (get_configured_target, with_rule_context_eval, use_configuration); the test moves to blaze_sky_top/src/tests. Whether every helper the Java test uses is there: owner
- `blaze_packages/src/starlark_defs/tests_ignored.rs`: 161 `test_rule_implementation`, 385 `string_keyed_label_dict_with_split_configuration`, 392 `initializer_label_keyed_string_dict`, 399 `label_list_dict_with_split_configuration`, 404 `initializer_label_list_dict`, 534 `test_analysis_test_duplicate_name_different_attrs_different_package`

**5 × `DUP`**: "needs MODULE_FILE SkyFunction harness (include label validation is in ModuleFileFunction)"
  
Evidence / note: runs under the same name in the sibling file module_file_function_test.rs (harness: tests/skyframe_common/mod.rs)
- `blaze_bzlmod/tests/module_file_globals_test.rs`: 362 `test_root_module_include_bad_other_repo_label`, 366 `test_root_module_include_bad_relative_label`, 370 `test_root_module_include_bad_not_ending_in_module_bazel`, 374 `test_root_module_include_bad_starts_with_period`, 378 `test_root_module_include_bad_bad_label_syntax`

**4 × `H-TESTRULES`**: "BLAZE GAP: unported!("ConfiguredRuleClassProvider.getNativeAspectClassMap") in build_view.rs for the native test aspect AspectApplyingToFiles (TestAspects, registered by Java's test rule class provider)"
  
Evidence / note: the named site is gone (no unported! in build_view.rs; configured_rule_class_provider.rs:91 get_native_aspect_class_map), but the test still needs the native test aspect AspectApplyingToFiles of TestAspects
- `blaze_sky_top/src/tests/aspect_test.rs`: 1022 `aspect_applying_to_files`, 1057 `aspect_applying_to_source_files_ignored`, 1080 `aspect_applying_to_package_group_ignored`, 1106 `duplicate_top_level_aspects_allowed_and_deduplicated`

**4 × `S-BVTC`**: "needs BuildViewTestCase (getCppCompileAction of a configured cc_library)"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs (get_configured_target, with_rule_context_eval, use_configuration); the test moves to blaze_sky_top/src/tests. Whether every helper the Java test uses is there: owner
- `blaze_rules/src/cpp/cpp_compile_action.rs`: 3767 `test_include_paths_outside_execution_root`, 3771 `test_absolute_include_paths_outside_execution_root`, 3775 `test_system_include_paths_outside_execution_root`, 3779 `test_absolute_system_include_paths_outside_execution_root`

**4 × `S-BVTC`**: "needs BuildViewTestCase analysis with a module registry (bzlmod + Starlark rules)"
  
Evidence / note: BuildViewTestCase exists with a fake registry (blaze_sky_top/src/testing/fake_registry.rs); the test moves to blaze_sky_top
- `blaze_actions/tests/runfiles_repo_mapping_manifest_test.rs`: 9 `diamond`, 17 `action_reruns_on_repo_mapping_change_repo_name`, 21 `action_reruns_on_repo_mapping_change_new_entry`, 25 `has_mapping_for_symlinks`

**4 × `S-FAULTFS`**: "needs Java's in-memory file system (injected failures)"
  
Evidence / note: blaze_vfs::testing::FaultInjectingFileSystem exists (used through Scratch::with_file_system, blaze_sky_loading/src/test_util.rs:50)
- `blaze_sky_loading/src/tests/file_function_test.rs`: 854 `test_unreadable_file_with_no_fast_digest`, 872 `test_filesystem_inconsistencies_get_fast_digest`, 873 `test_filesystem_inconsistencies_get_fast_digest_and_is_readable_failure`, 877 `test_file_access_exception`

**4 × `S-MOVE-RULES`**: "needs PythonUtils.GET_INIT_PY_FILES (rules/python; analysisMock.pySupport())"
  
Evidence / note: exists: blaze_rules/src/python/py_builtins.rs:74 (blaze_rules is above blaze_actions: the test moves there or to blaze_sky_top)
- `blaze_actions/tests/source_manifest_action_test.rs`: 278 `test_simple_file_writing`, 284 `test_source_only_formatting`, 290 `test_swig_libraries_trigger_init_dot_py_inclusion`, 294 `test_no_python_or_swig_libraries_do_not_trigger_init_dot_py_inclusion`

**4 × `S-SHELLESCAPE`**: "needs OptionsUtils.asShellEscapedString (not part of the options transcription)"
  
Evidence / note: exists: blaze_runtime/src/commands/bep.rs:1109 as_shell_escaped_string (pub(crate), no tests there); the four tests move to blaze_runtime
- `blaze_optdefs/src/common/options_utils.rs`: 211 `as_string_of_explicit_options`, 215 `as_string_of_explicit_options_correct_sorting_by_priority`, 219 `as_string_of_explicit_options_with_booleans`, 223 `as_string_of_explicit_options_multiple_options_are_multiple_times`

**3 × `DUP`**: "needs ExtensionArg.resolveToExtensionId and the bzlmod dep graph (AugmentedModule)"
  
Evidence / note: ModuleArg.resolve_to_module_keys (blaze_bzlmod/src/modcommand/module_arg.rs:174) and ExtensionArg.resolve_to_extension_id (extension_arg.rs:62) exist; the same tests run in blaze_bzlmod/tests/module_arg_test.rs and extension_arg_test.rs (0 ignored); placeholder redundant
- `blaze_optdefs/src/misc/extension_arg.rs`: 231 `resolve_good`, 235 `resolve_bad_label`, 239 `resolve_none_ortoo_many_modules`

**3 × `DUP`**: "needs MODULE_FILE SkyFunction harness (registries and patching of module files)"
  
Evidence / note: runs under the same name in the sibling file module_file_function_test.rs (harness: tests/skyframe_common/mod.rs)
- `blaze_bzlmod/tests/module_file_globals_test.rs`: 1199 `test_single_version_override_patches`, 1203 `test_single_version_override_patches_default_patch_strip_for_git_patch`, 1207 `test_single_version_override_patches_fails_on_rename`

**3 × `S-ACTIONTEMPLATE`**: "needs action templates (ACTION_TEMPLATE_EXPANSION), not ported"
  
Evidence / note: exist: blaze_analysis/src/actions/spawn_action_template.rs:31 (OutputPathMapper :27), blaze_sky_top/src/action_template_expansion_function.rs
- `blaze_sky_exec/tests/artifact_function_test.rs`: 302 `test_spawn_action_template`, 306 `test_consecutive_spawn_action_templates`, 310 `test_action_template_generates_multiple_output_trees_from_different_actions`

**3 × `S-BITC`**: "needs an in-process build; retries and codes: blaze_bes transport tests"
  
Evidence / note: BuildIntegrationTestCase exists: blaze_buildtool_testing/src/lib.rs:242 (ten test files use it); it depends on this crate, so the test moves to blaze_buildtool_testing/tests
- `blaze_runtime/src/commands/bep.rs`: 4077 `test_after_command_wait_for_upload_complete_retryable_error_early_in_stream`, 4081 `test_after_command_wait_for_upload_complete_permission_denied_error_early_in_stream`, 4085 `test_after_command_wait_for_upload_complete_invalid_argument_error_early_in_stream`

**3 × `S-BVTC`**: "needs BuildViewTestCase (Starlark rule analysis) and StrippingPathMapper"
  
Evidence / note: both exist: BuildViewTestCase (blaze_sky_top/src/testing) and StrippingPathMapper (blaze_actions/src/analysis/actions/stripping_path_mapper.rs:32)
- `blaze_actions/tests/path_mappers_test.rs`: 11 `starlark_rule_opted_in_via_execution_requirements`, 15 `starlark_rule_opted_in_via_modify_execution_info`, 19 `starlark_rule_string_executable_path`

**3 × `S-PLTC`**: "needs BUILD loading (PackageLoadingTestCase)"
  
Evidence / note: exists: blaze_sky_loading/src/tests/package_loading_test_case.rs:43 PackageLoadingTestCase and the public blaze_sky_loading::test_util::TestSetup (test_util.rs:180)
- `blaze_packages/src/target/target_utils.rs`: 503 `test_filter_by_tag`, 510 `test_execution_info`, 517 `test_filter_by_size`

**2 × `DUP`**: "needs MODULE_FILE SkyFunction harness (registries)"
  
Evidence / note: runs under the same name in the sibling file module_file_function_test.rs (harness: tests/skyframe_common/mod.rs)
- `blaze_bzlmod/tests/module_file_globals_test.rs`: 518 `test_registries_cascade`, 550 `test_registry_override`

**2 × `DUP`**: "not ported yet: asserts ModuleExtensionUsage values built by ModuleFileGlobals"
  
Evidence / note: runs under the same name in the sibling file module_file_globals_test.rs
- `blaze_bzlmod/tests/module_file_function_test.rs`: 749 `test_module_extensions_duplicate_proxy_as_root`, 753 `test_module_extensions_duplicate_proxy_as_dep`

**2 × `DUP`**: "not ported yet: asserts ModuleFileGlobals use_repo errors"
  
Evidence / note: runs under the same name in the sibling file module_file_globals_test.rs
- `blaze_bzlmod/tests/module_file_function_test.rs`: 757 `test_module_extensions_repo_name_collision_local_repo_name`, 761 `test_module_extensions_repo_name_collision_exported_repo_name`

**2 × `S-ACTIONTEMPLATE`**: "needs SpawnActionTemplate with an OutputPathMapper, not ported"
  
Evidence / note: exist: blaze_analysis/src/actions/spawn_action_template.rs:31 (OutputPathMapper :27), blaze_sky_top/src/action_template_expansion_function.rs
- `blaze_sky_top/tests/action_template_expansion_function_test.rs`: 503 `test_throws_on_action_conflict`, 507 `test_throws_on_artifact_prefix_conflict`

**2 × `S-BITC`**: "needs BuildIntegrationTestCase and ActionExecutionInactivityWatchdog"
  
Evidence / note: BuildIntegrationTestCase exists (blaze_buildtool_testing/src/lib.rs:242); check ActionExecutionInactivityWatchdog separately
- `blaze_buildtool/tests/progress_reporting_test.rs`: 15 `test_preparing_message`, 20 `test_wait_for_resources`

**2 × `S-BITC`**: "needs an in-process build; the line is compared with the oracle (BES runs)"
  
Evidence / note: BuildIntegrationTestCase exists: blaze_buildtool_testing/src/lib.rs:242 (ten test files use it); it depends on this crate, so the test moves to blaze_buildtool_testing/tests
- `blaze_runtime/src/commands/bep.rs`: 4065 `test_before_command_grpc_reports_bes_results_url`, 4069 `test_after_command_grpc_reports_bes_results_url`

**2 × `S-BVTC`**: "needs StarlarkOptionsTestCase (BuildViewTestCase); end to end: not covered (needs the build event protocol stream)"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs; StarlarkOptionsTestCase (src/test/java/.../starlark/util/StarlarkOptionsTestCase.java) is a thin subclass; tests move to blaze_sky_top
- `blaze_runtime/tests/starlark_options_parsing_test.rs`: 132 `test_expected_build_event_output_as_flag`, 133 `test_expected_build_event_output_as_target`

**2 × `S-BVTC`**: "needs an analysis test harness (Java getConfiguredTarget / createRuleContext on a BuildViewTestCase); the macro involved is a legacy macro"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs (get_configured_target, with_rule_context_eval, use_configuration); the test moves to blaze_sky_top/src/tests. Whether every helper the Java test uses is there: owner
- `blaze_packages/src/starlark_defs/tests_ignored.rs`: 366 `rule_definition_environment_digest_accounts_for_function_when_creating_rule_with_a_macro`, 371 `rule_definition_environment_digest_accounts_for_attrs_when_creating_rule_with_macro`

**2 × `S-BVTC`**: "needs analysis (AnalysisTestUtil.execOptions)"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs (get_configured_target, with_rule_context_eval, use_configuration); the test moves to blaze_sky_top/src/tests. Whether every helper the Java test uses is there: owner
- `blaze_build_config/src/fragments/python_configuration.rs`: 154 `get_exec_copies_most_values`
- `blaze_rules/src/fragments/python_configuration.rs`: 146 `get_exec_copies_most_values`

**2 × `S-BVTC`**: "needs analysis (BuildViewTestCase.update with a Java-registered implementation)"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs (get_configured_target, with_rule_context_eval, use_configuration); the test moves to blaze_sky_top/src/tests. Whether every helper the Java test uses is there: owner
- `blaze_packages/src/starlark_defs/tests_ignored.rs`: 480 `extend_rule_controlled_parameters_fail`, 487 `extend_rule_not_extendable`

**2 × `S-FAULTFS`**: "needs a file system whose read fails with an IOException (Java CustomInMemoryFs.throwExceptionOnGetInputStream); the harness runs on the real file system"
  
Evidence / note: no longer true: Scratch::with_file_system (blaze_sky_loading/src/test_util.rs:50) wraps blaze_vfs::testing::FaultInjectingFileSystem; whether it covers this fault (stubStat, readdir failure): owner
- `blaze_sky_loading/src/tests/package_function_test.rs`: 1820 `test_package_loading_error_on_io_exception_reading_build_file`, 1821 `test_package_loading_error_on_io_exception_reading_bzl_file`

**2 × `S-GAP`**: "BLAZE GAP: unported CommandHelper.buildWindowsBatchCommandConstructor (crates/blaze_rules/src/generic/genrule.rs, GenRuleBase.create cmd_bat branch)"
  
Evidence / note: ported: blaze_analysis/src/rule/command_helper.rs:436,443; called from blaze_rules/src/generic/genrule.rs:271,277. The tests have bodies
- `blaze_sky_top/src/tests/gen_rule_windows_configured_target_test.rs`: 101 `test_cmd_batch_is_preferred`, 171 `test_script_file_is_used_for_batch_cmd`

**2 × `S-GAP`**: "BLAZE GAP: unported CommandHelper.buildWindowsPowershellCommandConstructor (crates/blaze_rules/src/generic/genrule.rs, GenRuleBase.create cmd_ps branch)"
  
Evidence / note: ported: blaze_analysis/src/rule/command_helper.rs:436,443; called from blaze_rules/src/generic/genrule.rs:271,277. The tests have bodies
- `blaze_sky_top/src/tests/gen_rule_windows_configured_target_test.rs`: 136 `test_cmd_ps_is_preferred`, 205 `test_script_file_is_used_for_powershell_cmd`

**2 × `S-GAP`**: "BLAZE GAP: unported StarlarkAttrModule.StarlarkMaterializer (attr.label_list(materializer = ...), blaze_packages starlark_defs/attr_module.rs:444)"
  
Evidence / note: ported: blaze_packages/src/starlark_defs/attr_module.rs:536 and blaze_analysis/src/starlark/starlark_materializer.rs
- `blaze_sky_top/src/tests/starlark_aspect_attr_aspects_function_test.rs`: 1105 `aspect_on_materializing_target_attr_aspects_func_used`, 1189 `aspect_on_dependency_resolution_targets_attr_aspects_func_used`

**2 × `S-GAP`**: "BLAZE GAP: unported!("RuleConfiguredTargetBuilder.createExtraActionProvider") (blaze_analysis rule_configured_target_builder.rs)"
  
Evidence / note: ported: blaze_analysis/src/extra/extra_action_utils.rs:38; no unported! left in rule_configured_target_builder.rs
- `blaze_sky_top/src/tests/starlark_defined_aspects_test_2.rs`: 560 `top_level_aspects_and_extra_actions`, 599 `top_level_aspects_and_extra_actions_with_conflict`

**2 × `S-PATHMAPPER`**: "needs PathMapper other than NOOP (path mapping is not ported)"
  
Evidence / note: path mapping is ported: blaze_actions/src/analysis/actions/stripping_path_mapper.rs:32, blaze_exec/src/actions/path_mapper.rs:18 PathMapper::Mapped
- `blaze_exec/tests/spawn_input_expander_test.rs`: 398 `test_runfiles_two_files_path_mapped`, 482 `test_runfiles_with_tree_artifacts_path_mapped`

**2 × `S-PATHMAPPER`**: "needs a non-noop PathMapper (path mapping is not ported)"
  
Evidence / note: path mapping is ported: blaze_actions/src/analysis/actions/stripping_path_mapper.rs:32, blaze_exec/src/actions/path_mapper.rs:18 PathMapper::Mapped
- `blaze_exec/tests/sandbox_helpers_test.rs`: 1023 `move_outputs_mapped_path_moved_to_unmapped_path_force_copy_false`, 1027 `move_outputs_mapped_path_moved_to_unmapped_path_force_copy_true`

**2 × `S-PLTC`**: "needs PACKAGE (assertTargetError)"
  
Evidence / note: exists: blaze_sky_loading/src/tests/package_loading_test_case.rs:43 PackageLoadingTestCase and the public blaze_sky_loading::test_util::TestSetup (test_util.rs:180)
- `blaze_sky_loading/src/tests/repo_file_function_test.rs`: 28 `cant_call_repo_twice`, 36 `restricted_syntax`

**2 × `S-SINGLE`**: "needs persistent workers (WorkerPool, WorkerKey), which are not ported"
  
Evidence / note: exist: blaze_exec/src/worker/worker_pool.rs:28, worker_key.rs:53
- `blaze_exec/tests/resource_manager_test.rs`: 716 `test_acquire_with_worker_acquire_and_release`, 720 `test_invalidate_and_close`

**1 × `DUP`**: "ModuleFileGlobals.validateModuleName is agent A's (module_file) unit test"
  
Evidence / note: runs in the sibling file
- `blaze_bzlmod/tests/module_file_function_test.rs`: 813 `validate_module_name`

**1 × `DUP`**: "execution is in blaze_exec, which depends on this crate; ported there: tests/analysis_actions_execute_test.rs executable_symlink_to_non_executable_file_fails"
  
Evidence / note: reason itself says the test runs in blaze_exec tests/analysis_actions_execute_test.rs (verified: lines 406-505 run); the placeholder is redundant
- `blaze_actions/tests/executable_symlink_action_test.rs`: 180 `test_fail_if_input_is_not_executable`

**1 × `DUP`**: "execution is in blaze_exec, which depends on this crate; ported there: tests/analysis_actions_execute_test.rs test_symlink_to_absolute_path"
  
Evidence / note: reason itself says the test runs in blaze_exec tests/analysis_actions_execute_test.rs (verified: lines 406-505 run); the placeholder is redundant
- `blaze_actions/tests/symlink_action_test.rs`: 204 `test_symlink_to_absolute_path`

**1 × `DUP`**: "execution is in blaze_exec, which depends on this crate; ported there: tests/analysis_actions_execute_test.rs test_symlink_to_output_file"
  
Evidence / note: reason itself says the test runs in blaze_exec tests/analysis_actions_execute_test.rs (verified: lines 406-505 run); the placeholder is redundant
- `blaze_actions/tests/symlink_action_test.rs`: 194 `test_symlink_to_output_file`

**1 × `DUP`**: "execution is in blaze_exec, which depends on this crate; ported there: tests/analysis_actions_execute_test.rs test_symlink_to_output_tree"
  
Evidence / note: reason itself says the test runs in blaze_exec tests/analysis_actions_execute_test.rs (verified: lines 406-505 run); the placeholder is redundant
- `blaze_actions/tests/symlink_action_test.rs`: 199 `test_symlink_to_output_tree`

**1 × `DUP`**: "execution is in blaze_exec, which depends on this crate; ported there: tests/analysis_actions_execute_test.rs test_symlink_to_source_directory_use_exec_root_for_source_false and ..._true"
  
Evidence / note: reason itself says the test runs in blaze_exec tests/analysis_actions_execute_test.rs (verified: lines 406-505 run); the placeholder is redundant
- `blaze_actions/tests/symlink_action_test.rs`: 189 `test_symlink_to_source_directory`

**1 × `DUP`**: "execution is in blaze_exec, which depends on this crate; ported there: tests/analysis_actions_execute_test.rs test_symlink_to_source_file_use_exec_root_for_source_false and ..._true"
  
Evidence / note: reason itself says the test runs in blaze_exec tests/analysis_actions_execute_test.rs (verified: lines 406-505 run); the placeholder is redundant
- `blaze_actions/tests/symlink_action_test.rs`: 184 `test_symlink_to_source_file`

**1 × `DUP`**: "needs ArchivedTreeArtifact (not ported)"
  
Evidence / note: the same-named test runs in blaze_exec/tests/skyframe_tree_artifact_value_test.rs:145 and :201; placeholder redundant
- `blaze_exec/src/actions/input_metadata_provider.rs`: 719 `creates_correct_value_with_archived_representation`

**1 × `DUP`**: "needs MODULE_FILE SkyFunction harness (non-root include check is in ModuleFileFunction)"
  
Evidence / note: runs under the same name in the sibling file module_file_function_test.rs (harness: tests/skyframe_common/mod.rs)
- `blaze_bzlmod/tests/module_file_globals_test.rs`: 522 `test_non_root_module_cannot_use_include`

**1 × `DUP`**: "needs MODULE_FILE SkyFunction harness (registry lookup in ModuleFileFunction)"
  
Evidence / note: runs under the same name in the sibling file module_file_function_test.rs (harness: tests/skyframe_common/mod.rs)
- `blaze_bzlmod/tests/module_file_globals_test.rs`: 514 `forgot_version`

**1 × `DUP`**: "needs MODULE_FILE SkyFunction harness (root override check is in ModuleFileFunction)"
  
Evidence / note: runs under the same name in the sibling file module_file_function_test.rs (harness: tests/skyframe_common/mod.rs)
- `blaze_bzlmod/tests/module_file_globals_test.rs`: 198 `test_root_module_bad_self_override`

**1 × `DUP`**: "needs MODULE_FILE SkyFunction harness (the isolated-usage import check is in ModuleFileFunction)"
  
Evidence / note: runs under the same name in the sibling file module_file_function_test.rs (harness: tests/skyframe_common/mod.rs)
- `blaze_bzlmod/tests/module_file_globals_test.rs`: 1026 `isolated_usage_without_imports`

**1 × `DUP`**: "needs TreeArtifactCompositeFileArtifactValue with a resolved path (not ported)"
  
Evidence / note: the same-named test runs in blaze_exec/tests/skyframe_tree_artifact_value_test.rs:145 and :201; placeholder redundant
- `blaze_exec/src/actions/input_metadata_provider.rs`: 723 `creates_correct_value_with_resolved_path`

**1 × `DUP`**: "needs the BuildViewTestCase analysis harness (configured target functions)"
  
Evidence / note: BuildViewTestCase exists and the same Java test runs at blaze_sky_top/src/tests/build_view_test.rs:29; placeholder redundant
- `blaze_sky_top/src/build_view.rs`: 1006 `test_rule_configured_target`

**1 × `DUP`**: "not ported yet: asserts ModuleExtensionUsage values built by ModuleFileGlobals (agent A's use_extension tests)"
  
Evidence / note: runs under the same name in the sibling file module_file_globals_test.rs
- `blaze_bzlmod/tests/module_file_function_test.rs`: 745 `test_module_extensions_good`

**1 × `DUP`**: "not ported yet: asserts ModuleExtensionUsage values of use_repo_rule"
  
Evidence / note: runs under the same name in the sibling file module_file_globals_test.rs
- `blaze_bzlmod/tests/module_file_function_test.rs`: 765 `test_module_extensions_innate`

**1 × `DUP`**: "this crate's process-wrapper builder has no addExecutionInfo (repository rules have no execution info); the test is ported with the full builder in blaze_exec/tests/local_process_wrapper_test.rs"
  
Evidence / note: runs in blaze_exec/tests/local_process_wrapper_test.rs:75; placeholder redundant
- `blaze_repo_rules/src/starlark/base_external_context.rs`: 2925 `test_process_wrapper_command_line_builder_with_execution_info`

**1 × `S-ACTIONTEMPLATE`**: "needs SpawnActionTemplate (ActionsTestUtil.createDummySpawnActionTemplate), not ported"
  
Evidence / note: exist: blaze_analysis/src/actions/spawn_action_template.rs:31 (OutputPathMapper :27), blaze_sky_top/src/action_template_expansion_function.rs
- `blaze_sky_top/tests/action_template_expansion_function_test.rs`: 499 `test_action_template_expansion_function`

**1 × `S-BITC`**: "needs BuildIntegrationTestCase"
  
Evidence / note: BuildIntegrationTestCase exists: blaze_buildtool_testing/src/lib.rs:242 (ten test files use it); it depends on this crate, so the test moves to blaze_buildtool_testing/tests
- `blaze_buildtool/tests/progress_reporting_test.rs`: 10 `test_additional_info`

**1 × `S-BITC`**: "needs a build with a file transport whose output stream closes late (BuildIntegrationTestCase); the mode logic is covered by the tests above"
  
Evidence / note: BuildIntegrationTestCase exists: blaze_buildtool_testing/src/lib.rs:242 (ten test files use it); it depends on this crate, so the test moves to blaze_buildtool_testing/tests
- `blaze_runtime/src/commands/bep.rs`: 3927 `test_after_command_build_event_file_wait_for_upload_complete`

**1 × `S-BITC`**: "needs an in-process build (BuildIntegrationTestCase); transport creation: blaze_bep's file transport tests and the oracle comparison of BES runs"
  
Evidence / note: BuildIntegrationTestCase exists: blaze_buildtool_testing/src/lib.rs:242 (ten test files use it); it depends on this crate, so the test moves to blaze_buildtool_testing/tests
- `blaze_runtime/src/commands/bep.rs`: 4033 `test_creates_streamer_for_text_format_file_transport`

**1 × `S-BITC`**: "needs an in-process build with flagsets (BuildIntegrationTestCase)"
  
Evidence / note: BuildIntegrationTestCase exists: blaze_buildtool_testing/src/lib.rs:242 (ten test files use it); it depends on this crate, so the test moves to blaze_buildtool_testing/tests
- `blaze_runtime/src/commands/bep.rs`: 4169 `command_line_events_includes_flags_from_flagsets`

**1 × `S-BITC`**: "needs an in-process build; the check itself is blaze_bes::module::create_bes_transport"
  
Evidence / note: BuildIntegrationTestCase exists: blaze_buildtool_testing/src/lib.rs:242 (ten test files use it); it depends on this crate, so the test moves to blaze_buildtool_testing/tests
- `blaze_runtime/src/commands/bep.rs`: 4061 `test_creates_streamer_for_grpc_runs_per_test_too_high_disables_streaming`

**1 × `S-BITC`**: "needs an in-process build; the retry limit and its message: blaze_bes transport tests and the oracle comparison (unreachable backend)"
  
Evidence / note: BuildIntegrationTestCase exists: blaze_buildtool_testing/src/lib.rs:242 (ten test files use it); it depends on this crate, so the test moves to blaze_buildtool_testing/tests
- `blaze_runtime/src/commands/bep.rs`: 4049 `test_retry_count`

**1 × `S-BITC`**: "needs an in-process build; the supplier is blaze_bep::bep_module's ThrowingBuildEventArtifactUploaderSupplier"
  
Evidence / note: BuildIntegrationTestCase exists: blaze_buildtool_testing/src/lib.rs:242 (ten test files use it); it depends on this crate, so the test moves to blaze_buildtool_testing/tests
- `blaze_runtime/src/commands/bep.rs`: 4093 `test_uploader_sharing`

**1 × `S-BVTC`**: "needs BuildViewTestCase (Starlark rule analysis, execution) and StrippingPathMapper"
  
Evidence / note: both exist: BuildViewTestCase (blaze_sky_top/src/testing) and StrippingPathMapper (blaze_actions/src/analysis/actions/stripping_path_mapper.rs:32)
- `blaze_actions/tests/path_mappers_test.rs`: 39 `starlark_rule_inputs_outputs_collision`

**1 × `S-BVTC`**: "needs BuildViewTestCase (java_library analysis and spawn creation with StrippingPathMapper)"
  
Evidence / note: both exist: BuildViewTestCase (blaze_sky_top/src/testing) and StrippingPathMapper (blaze_actions/src/analysis/actions/stripping_path_mapper.rs:32)
- `blaze_actions/tests/path_mappers_test.rs`: 7 `java_library_with_javacopts`

**1 × `S-BVTC`**: "needs BuildViewTestCase analysis of a rule on an execution platform with exec_properties (getConfiguredTarget, getGeneratingAction), which the builder-level fixture does not have"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs (get_configured_target, with_rule_context_eval, use_configuration); the test moves to blaze_sky_top/src/tests. Whether every helper the Java test uses is there: owner
- `blaze_exec/tests/spawn_action_test.rs`: 219 `test_execution_info_from_execution_platform`

**1 × `S-BVTC`**: "needs BuildViewTestCase analysis of an aspect (getConfiguredTarget, the aspect's generating action), which the builder-level fixture does not have"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs (get_configured_target, with_rule_context_eval, use_configuration); the test moves to blaze_sky_top/src/tests. Whether every helper the Java test uses is there: owner
- `blaze_exec/tests/spawn_action_test.rs`: 508 `test_get_extra_action_info_on_aspects`

**1 × `S-BVTC`**: "needs BuildViewTestCase analysis with a module registry and FilesToRunProvider"
  
Evidence / note: BuildViewTestCase exists with a fake registry (blaze_sky_top/src/testing/fake_registry.rs); the test moves to blaze_sky_top
- `blaze_actions/tests/runfiles_repo_mapping_manifest_test.rs`: 29 `repo_mapping_on_files_to_run_provider`

**1 × `S-BVTC`**: "needs BuildViewTestCase analysis with a module registry and toolchain resolution"
  
Evidence / note: BuildViewTestCase exists with a fake registry (blaze_sky_top/src/testing/fake_registry.rs); the test moves to blaze_sky_top
- `blaze_actions/tests/runfiles_repo_mapping_manifest_test.rs`: 13 `runfiles_from_toolchain`

**1 × `S-BVTC`**: "needs BuildViewTestCase analysis with module extensions (compactRepoMapping=false)"
  
Evidence / note: BuildViewTestCase exists with a fake registry (blaze_sky_top/src/testing/fake_registry.rs); the test moves to blaze_sky_top
- `blaze_actions/tests/runfiles_repo_mapping_manifest_test.rs`: 38 `runfiles_from_extension_compact_repo_mapping_false`

**1 × `S-BVTC`**: "needs BuildViewTestCase analysis with module extensions (compactRepoMapping=true)"
  
Evidence / note: BuildViewTestCase exists with a fake registry (blaze_sky_top/src/testing/fake_registry.rs); the test moves to blaze_sky_top
- `blaze_actions/tests/runfiles_repo_mapping_manifest_test.rs`: 34 `runfiles_from_extension_compact_repo_mapping_true`

**1 × `S-BVTC`**: "needs Bzlmod (MODULE.bazel registry), PACKAGE and analysis"
  
Evidence / note: BuildViewTestCase with fake registry exists in blaze_sky_top
- `blaze_sky_loading/src/tests/repo_file_function_test.rs`: 24 `repo_file_in_an_external_repo`

**1 × `S-BVTC`**: "needs PACKAGE and analysis (feature merging)"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs (get_configured_target, with_rule_context_eval, use_configuration); the test moves to blaze_sky_top/src/tests. Whether every helper the Java test uses is there: owner
- `blaze_sky_loading/src/tests/repo_file_function_test.rs`: 32 `feature_merger`

**1 × `S-BVTC`**: "needs PACKAGE and analysis (getConfiguredTarget, rule attributes)"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs (get_configured_target, with_rule_context_eval, use_configuration); the test moves to blaze_sky_top/src/tests. Whether every helper the Java test uses is there: owner
- `blaze_sky_loading/src/tests/repo_file_function_test.rs`: 20 `repo_file_in_the_main_repo`

**1 × `S-BVTC`**: "needs RunEnvironmentInfo instances (analysis)"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs (get_configured_target, with_rule_context_eval, use_configuration); the test moves to blaze_sky_top/src/tests. Whether every helper the Java test uses is there: owner
- `blaze_packages/src/starlark_defs/testing.rs`: 342 `test_environment`

**1 × `S-BVTC`**: "needs StarlarkOptionsTestCase (BuildViewTestCase); end to end: needs --keep_going on the native parser; flags-probe case 35"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs; StarlarkOptionsTestCase (src/test/java/.../starlark/util/StarlarkOptionsTestCase.java) is a thin subclass; tests move to blaze_sky_top
- `blaze_runtime/tests/starlark_options_parsing_test.rs`: 117 `test_bad_flag_keep_going`

**1 × `S-BVTC`**: "needs StarlarkOptionsTestCase (BuildViewTestCase); end to end: not covered (needs --build_tests_only)"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs; StarlarkOptionsTestCase (src/test/java/.../starlark/util/StarlarkOptionsTestCase.java) is a thin subclass; tests move to blaze_sky_top
- `blaze_runtime/tests/starlark_options_parsing_test.rs`: 131 `test_options_are_parsed_with_build_tests_only`

**1 × `S-BVTC`**: "needs StarlarkOptionsTestCase (BuildViewTestCase); end to end: scripts/w4/flags-probe case 3"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs; StarlarkOptionsTestCase (src/test/java/.../starlark/util/StarlarkOptionsTestCase.java) is a thin subclass; tests move to blaze_sky_top
- `blaze_runtime/tests/starlark_options_parsing_test.rs`: 120 `test_no_prefixed_boolean_flag`

**1 × `S-BVTC`**: "needs StarlarkOptionsTestCase (BuildViewTestCase); end to end: scripts/w4/flags-probe case 3 (no WORKSPACE repositories in Bazel 9 corpus)"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs; StarlarkOptionsTestCase (src/test/java/.../starlark/util/StarlarkOptionsTestCase.java) is a thin subclass; tests move to blaze_sky_top
- `blaze_runtime/tests/starlark_options_parsing_test.rs`: 121 `test_no_prefixed_boolean_flag_with_workspace`

**1 × `S-BVTC`**: "needs StarlarkOptionsTestCase (BuildViewTestCase); end to end: scripts/w4/flags-probe case 31 (@//, @flags_probe//)"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs; StarlarkOptionsTestCase (src/test/java/.../starlark/util/StarlarkOptionsTestCase.java) is a thin subclass; tests move to blaze_sky_top
- `blaze_runtime/tests/starlark_options_parsing_test.rs`: 116 `test_flag_name_with_external_repo`

**1 × `S-BVTC`**: "needs StarlarkOptionsTestCase (BuildViewTestCase); end to end: scripts/w4/flags-probe case 32"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs; StarlarkOptionsTestCase (src/test/java/.../starlark/util/StarlarkOptionsTestCase.java) is a thin subclass; tests move to blaze_sky_top
- `blaze_runtime/tests/starlark_options_parsing_test.rs`: 125 `test_multiple_flags`

**1 × `S-BVTC`**: "needs StarlarkOptionsTestCase (BuildViewTestCase); end to end: scripts/w4/flags-probe case 37"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs; StarlarkOptionsTestCase (src/test/java/.../starlark/util/StarlarkOptionsTestCase.java) is a thin subclass; tests move to blaze_sky_top
- `blaze_runtime/tests/starlark_options_parsing_test.rs`: 128 `test_wrong_value_type_int`

**1 × `S-BVTC`**: "needs StarlarkOptionsTestCase (BuildViewTestCase); end to end: scripts/w4/flags-probe case 39"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs; StarlarkOptionsTestCase (src/test/java/.../starlark/util/StarlarkOptionsTestCase.java) is a thin subclass; tests move to blaze_sky_top
- `blaze_runtime/tests/starlark_options_parsing_test.rs`: 122 `test_no_prefixed_non_boolean_flag`

**1 × `S-BVTC`**: "needs StarlarkOptionsTestCase (BuildViewTestCase); end to end: scripts/w4/flags-probe case 40"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs; StarlarkOptionsTestCase (src/test/java/.../starlark/util/StarlarkOptionsTestCase.java) is a thin subclass; tests move to blaze_sky_top
- `blaze_runtime/tests/starlark_options_parsing_test.rs`: 129 `test_wrong_value_type_bool`

**1 × `S-BVTC`**: "needs StarlarkOptionsTestCase (BuildViewTestCase); end to end: scripts/w4/flags-probe case 41"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs; StarlarkOptionsTestCase (src/test/java/.../starlark/util/StarlarkOptionsTestCase.java) is a thin subclass; tests move to blaze_sky_top
- `blaze_runtime/tests/starlark_options_parsing_test.rs`: 118 `test_non_flag_parsing`

**1 × `S-BVTC`**: "needs StarlarkOptionsTestCase (BuildViewTestCase); end to end: scripts/w4/flags-probe case 42"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs; StarlarkOptionsTestCase (src/test/java/.../starlark/util/StarlarkOptionsTestCase.java) is a thin subclass; tests move to blaze_sky_top
- `blaze_runtime/tests/starlark_options_parsing_test.rs`: 126 `test_non_build_setting`

**1 × `S-BVTC`**: "needs StarlarkOptionsTestCase (BuildViewTestCase); end to end: scripts/w4/flags-probe case 43"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs; StarlarkOptionsTestCase (src/test/java/.../starlark/util/StarlarkOptionsTestCase.java) is a thin subclass; tests move to blaze_sky_top
- `blaze_runtime/tests/starlark_options_parsing_test.rs`: 140 `flag_is_alias_resolves_to_non_build_setting_target`

**1 × `S-BVTC`**: "needs StarlarkOptionsTestCase (BuildViewTestCase); end to end: scripts/w4/flags-probe case 45"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs; StarlarkOptionsTestCase (src/test/java/.../starlark/util/StarlarkOptionsTestCase.java) is a thin subclass; tests move to blaze_sky_top
- `blaze_runtime/tests/starlark_options_parsing_test.rs`: 127 `test_non_rule_configured_target`

**1 × `S-BVTC`**: "needs StarlarkOptionsTestCase (BuildViewTestCase); end to end: scripts/w4/flags-probe case 49"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs; StarlarkOptionsTestCase (src/test/java/.../starlark/util/StarlarkOptionsTestCase.java) is a thin subclass; tests move to blaze_sky_top
- `blaze_runtime/tests/starlark_options_parsing_test.rs`: 136 `flag_references_exactly_one_target`

**1 × `S-BVTC`**: "needs StarlarkOptionsTestCase (BuildViewTestCase); end to end: scripts/w4/flags-probe case 50"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs; StarlarkOptionsTestCase (src/test/java/.../starlark/util/StarlarkOptionsTestCase.java) is a thin subclass; tests move to blaze_sky_top
- `blaze_runtime/tests/starlark_options_parsing_test.rs`: 138 `flag_is_alias_cycle`

**1 × `S-BVTC`**: "needs StarlarkOptionsTestCase (BuildViewTestCase); end to end: scripts/w4/flags-probe case 6"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs; StarlarkOptionsTestCase (src/test/java/.../starlark/util/StarlarkOptionsTestCase.java) is a thin subclass; tests move to blaze_sky_top
- `blaze_runtime/tests/starlark_options_parsing_test.rs`: 115 `test_flag_equals_value_form`

**1 × `S-BVTC`**: "needs StarlarkOptionsTestCase (BuildViewTestCase); end to end: scripts/w4/flags-probe cases 14, 62 and 69"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs; StarlarkOptionsTestCase (src/test/java/.../starlark/util/StarlarkOptionsTestCase.java) is a thin subclass; tests move to blaze_sky_top
- `blaze_runtime/tests/starlark_options_parsing_test.rs`: 134 `test_allow_multiple_string_flag`

**1 × `S-BVTC`**: "needs StarlarkOptionsTestCase (BuildViewTestCase); end to end: scripts/w4/flags-probe cases 16 and 68"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs; StarlarkOptionsTestCase (src/test/java/.../starlark/util/StarlarkOptionsTestCase.java) is a thin subclass; tests move to blaze_sky_top
- `blaze_runtime/tests/starlark_options_parsing_test.rs`: 135 `test_repeated_string_list_flag`

**1 × `S-BVTC`**: "needs StarlarkOptionsTestCase (BuildViewTestCase); end to end: scripts/w4/flags-probe cases 2, 4 and 5"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs; StarlarkOptionsTestCase (src/test/java/.../starlark/util/StarlarkOptionsTestCase.java) is a thin subclass; tests move to blaze_sky_top
- `blaze_runtime/tests/starlark_options_parsing_test.rs`: 119 `test_boolean_flag`

**1 × `S-BVTC`**: "needs StarlarkOptionsTestCase (BuildViewTestCase); end to end: scripts/w4/flags-probe cases 21 and 22"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs; StarlarkOptionsTestCase (src/test/java/.../starlark/util/StarlarkOptionsTestCase.java) is a thin subclass; tests move to blaze_sky_top
- `blaze_runtime/tests/starlark_options_parsing_test.rs`: 137 `flag_is_alias`

**1 × `S-BVTC`**: "needs StarlarkOptionsTestCase (BuildViewTestCase); end to end: scripts/w4/flags-probe cases 23, 60, 61 and 63"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs; StarlarkOptionsTestCase (src/test/java/.../starlark/util/StarlarkOptionsTestCase.java) is a thin subclass; tests move to blaze_sky_top
- `blaze_runtime/tests/starlark_options_parsing_test.rs`: 124 `test_repeat_flag_last_one_wins`

**1 × `S-BVTC`**: "needs StarlarkOptionsTestCase (BuildViewTestCase); end to end: scripts/w4/flags-probe cases 38 and 46"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs; StarlarkOptionsTestCase (src/test/java/.../starlark/util/StarlarkOptionsTestCase.java) is a thin subclass; tests move to blaze_sky_top
- `blaze_runtime/tests/starlark_options_parsing_test.rs`: 123 `test_flag_without_value`

**1 × `S-BVTC`**: "needs StarlarkOptionsTestCase (BuildViewTestCase); end to end: scripts/w4/flags-probe cases 51 and 44 (an unconditional select is simplified at loading)"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs; StarlarkOptionsTestCase (src/test/java/.../starlark/util/StarlarkOptionsTestCase.java) is a thin subclass; tests move to blaze_sky_top
- `blaze_runtime/tests/starlark_options_parsing_test.rs`: 139 `flag_is_alias_uses_select`

**1 × `S-BVTC`**: "needs StarlarkOptionsTestCase (BuildViewTestCase); end to end: scripts/w4/flags-probe cases 7, 12, 15, 17 and 19"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs; StarlarkOptionsTestCase (src/test/java/.../starlark/util/StarlarkOptionsTestCase.java) is a thin subclass; tests move to blaze_sky_top
- `blaze_runtime/tests/starlark_options_parsing_test.rs`: 130 `test_dont_store_default_value`

**1 × `S-BVTC`**: "needs analysis (TrimTestConfigurationTest)"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs (get_configured_target, with_rule_context_eval, use_configuration); the test moves to blaze_sky_top/src/tests. Whether every helper the Java test uses is there: owner
- `blaze_build_config/src/fragments/test_configuration.rs`: 261 `trim_test_configuration_tests`

**1 × `S-BVTC`**: "needs analysis (XcodeConfigTest)"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs (get_configured_target, with_rule_context_eval, use_configuration); the test moves to blaze_sky_top/src/tests. Whether every helper the Java test uses is there: owner
- `blaze_build_config/src/fragments/apple_configuration.rs`: 418 `xcode_config_tests`

**1 × `S-BVTC`**: "needs analysis of BUILD files (TestSuiteTest.testTestSuiteRunfiles)"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs (get_configured_target, with_rule_context_eval, use_configuration); the test moves to blaze_sky_top/src/tests. Whether every helper the Java test uses is there: owner
- `blaze_rules/src/generic/test_suite.rs`: 160 `test_test_suite_runfiles`

**1 × `S-BVTC`**: "needs analysis of BUILD files (TestSuiteTest.testTestSuiteWithNonTestTarget)"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs (get_configured_target, with_rule_context_eval, use_configuration); the test moves to blaze_sky_top/src/tests. Whether every helper the Java test uses is there: owner
- `blaze_rules/src/generic/test_suite.rs`: 156 `test_test_suite_with_non_test_target`

**1 × `S-BVTC`**: "needs analysis test harness (BuildViewTestCase)"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs (get_configured_target, with_rule_context_eval, use_configuration); the test moves to blaze_sky_top/src/tests. Whether every helper the Java test uses is there: owner
- `blaze_rules/src/python/py_builtins.rs`: 937 `library_sandwich`

**1 × `S-BVTC`**: "needs analysis test harness (BuildViewTestCase, extra execution platforms)"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs (get_configured_target, with_rule_context_eval, use_configuration); the test moves to blaze_sky_top/src/tests. Whether every helper the Java test uses is there: owner
- `blaze_rules/src/fragments/apple_configuration.rs`: 278 `apple_fragment_single_arch_cpu_on_extra_exec_platform`

**1 × `S-BVTC`**: "needs analysis: Java reports 'Non-allowlisted attempt to use initializer.' from AllowlistChecker when the target is configured (getConfiguredTarget), not at loading"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs (get_configured_target, with_rule_context_eval, use_configuration); the test moves to blaze_sky_top/src/tests. Whether every helper the Java test uses is there: owner
- `blaze_sky_loading/src/tests/starlark_rule_class_functions_test.rs`: 1305 `initializer_allowlist`

**1 × `S-BVTC`**: "needs configured targets from analysis (StarlarkRuleContextTest dep[...] tests)"
  
Evidence / note: BuildViewTestCase exists: blaze_sky_top/src/testing/build_view_test_case.rs (get_configured_target, with_rule_context_eval, use_configuration); the test moves to blaze_sky_top/src/tests. Whether every helper the Java test uses is there: owner
- `blaze_analysis/src/configuredtargets/target_value.rs`: 532 `index_by_provider`

**1 × `S-FAULTFS`**: "needs a file system that reports inconsistent stats (Java CustomInMemoryFs.stubStat); the harness runs on the real file system"
  
Evidence / note: no longer true: Scratch::with_file_system (blaze_sky_loading/src/test_util.rs:50) wraps blaze_vfs::testing::FaultInjectingFileSystem; whether it covers this fault (stubStat, readdir failure): owner
- `blaze_sky_loading/src/tests/package_function_test.rs`: 1814 `test_propagates_filesystem_inconsistencies`

**1 × `S-FAULTFS`**: "needs a file system that turns a directory unreadable after readdir (Java CustomInMemoryFs.scheduleMakeUnreadableAfterReaddir); the harness runs on the real file system"
  
Evidence / note: no longer true: Scratch::with_file_system (blaze_sky_loading/src/test_util.rs:50) wraps blaze_vfs::testing::FaultInjectingFileSystem; whether it covers this fault (stubStat, readdir failure): owner
- `blaze_sky_loading/src/tests/package_function_test.rs`: 1816 `test_discrepancy_between_globbing_errors`

**1 × `S-FAULTFS`**: "needs a file system whose readdir fails for one directory and then recovers (Java overrides InMemoryFileSystem.readdir); the harness runs on the real file system"
  
Evidence / note: no longer true: Scratch::with_file_system (blaze_sky_loading/src/test_util.rs:50) wraps blaze_vfs::testing::FaultInjectingFileSystem; whether it covers this fault (stubStat, readdir failure): owner
- `blaze_sky_loading/src/tests/package_factory_test.rs`: 1657 `test_transient_errors_in_globbing`

**1 × `S-FAULTFS`**: "needs a file system whose stat fails with an IOException (Java CustomInMemoryFs.stubStatError); the harness runs on the real file system"
  
Evidence / note: no longer true: Scratch::with_file_system (blaze_sky_loading/src/test_util.rs:50) wraps blaze_vfs::testing::FaultInjectingFileSystem; whether it covers this fault (stubStat, readdir failure): owner
- `blaze_sky_loading/src/tests/package_function_test.rs`: 1819 `test_io_error_looking_for_subpackage_for_label_is_handled`

**1 × `S-FAULTFS`**: "needs a file system whose stat of a directory disagrees with its parent's listing (Java CustomInMemoryFs.stubStat(bazDir, null)); the harness runs on the real file system"
  
Evidence / note: no longer true: Scratch::with_file_system (blaze_sky_loading/src/test_util.rs:50) wraps blaze_vfs::testing::FaultInjectingFileSystem; whether it covers this fault (stubStat, readdir failure): owner
- `blaze_sky_loading/src/tests/package_function_test.rs`: 1815 `test_propagates_filesystem_inconsistencies_globbing`

**1 × `S-GAP`**: "BLAZE GAP: JavaStarlarkCommon.createCompilationAction with non-empty extra_args is unported! (java_starlark_common.rs)"
  
Evidence / note: no unported! left in blaze_rules/src/java/java_starlark_common.rs; extra_args: java_compilation_helper.rs:132 set_extra_args
- `blaze_sky_top/src/tests/java_compile_action_builder_test.rs`: 287 `test_extra_args_propagated`

**1 × `S-GAP`**: "BLAZE GAP: unported native rule factory ExtraActionFactory (extra_action rule; blaze_analysis rule/configured_target_factory.rs:523 RuleConfiguredTargetFactory.create)"
  
Evidence / note: ported: blaze_rules/src/extra/extra_action_factory.rs, registered in blaze_rules/src/extra/mod.rs:24
- `blaze_sky_top/src/tests/aspect_test.rs`: 741 `extra_actions_from_different_aspects_dont_conflict`

**1 × `S-INCREMENTAL`**: "asserts change pruning on a kept Skyframe graph after a BUILD file edit (incremental evaluation is not ported)"
  
Evidence / note: incremental evaluation exists: blaze_skyframe/src/differencer.rs (RecordingDifferencer), used by blaze_sky_top/src/skyframe_executor.rs; the harness of this file (a fresh evaluator per lookup) must keep its evaluator
- `blaze_sky_loading/src/tests/eval_macro_function_test.rs`: 212 `build_file_change_pruned_at_macro_instance`

**1 × `S-INCREMENTAL`**: "needs incremental re-evaluation (injection over an error)"
  
Evidence / note: incremental evaluation exists: blaze_skyframe/src/differencer.rs (RecordingDifferencer), used by blaze_sky_top/src/skyframe_executor.rs; the harness of this file (a fresh evaluator per lookup) must keep its evaluator
- `blaze_sky_loading/src/tests/file_function_test.rs`: 875 `test_injection_over_io_exception`

**1 × `S-MODULEFILE`**: "needs ModuleFileFunction (Starlark): --ignore_dev_dependency is applied while evaluating MODULE.bazel"
  
Evidence / note: ModuleFileFunction is ported in blaze_bzlmod (above blaze_bzlmod_model): tests/module_file_function_test.rs runs 62 cases on tests/skyframe_common; the test moves to blaze_bzlmod
- `blaze_bzlmod_model/tests/discovery_test.rs`: 345 `test_ignore_dev_dependency`

**1 × `S-MODULEFILE`**: "needs ModuleFileFunction (Starlark): a non-root module's dev_dependency nodep is dropped while evaluating its MODULE.bazel"
  
Evidence / note: ModuleFileFunction is ported in blaze_bzlmod (above blaze_bzlmod_model): tests/module_file_function_test.rs runs 62 cases on tests/skyframe_common; the test moves to blaze_bzlmod
- `blaze_bzlmod_model/tests/bazel_module_resolution_function_test.rs`: 707 `nodep_would_be_fulfilled_if_non_dev_dep`

**1 × `S-MODULEFILE`**: "needs ModuleFileFunction (Starlark): bazel_compatibility values are validated by module()"
  
Evidence / note: ModuleFileFunction is ported in blaze_bzlmod (above blaze_bzlmod_model): tests/module_file_function_test.rs runs 62 cases on tests/skyframe_common; the test moves to blaze_bzlmod
- `blaze_bzlmod_model/tests/bazel_module_resolution_function_test.rs`: 200 `test_bazel_invalid_compatibility`

**1 × `S-MODULEFILE`**: "needs ModuleFileFunction (Starlark): dev_dependency handling happens while evaluating MODULE.bazel"
  
Evidence / note: ModuleFileFunction is ported in blaze_bzlmod (above blaze_bzlmod_model): tests/module_file_function_test.rs runs 62 cases on tests/skyframe_common; the test moves to blaze_bzlmod
- `blaze_bzlmod_model/tests/discovery_test.rs`: 341 `test_dev_dependency`

**1 × `S-MODULEFILE`**: "needs ModuleFileFunction (Starlark): print() events come from MODULE.bazel evaluation"
  
Evidence / note: ModuleFileFunction is ported in blaze_bzlmod (above blaze_bzlmod_model): tests/module_file_function_test.rs runs 62 cases on tests/skyframe_common; the test moves to blaze_bzlmod
- `blaze_bzlmod_model/tests/bazel_module_resolution_function_test.rs`: 582 `test_print_behavior`

**1 × `S-MOVE-RULES`**: "needs JavaSemantics.JAVA_SOURCE / CppFileTypes; CppFileTypes is in blaze_rules, which depends on this crate"
  
Evidence / note: exists: blaze_rules/src/cpp/cpp_file_types.rs:9 FileType, :307 FileTypeSet (blaze_rules is above blaze_actions: the test moves there)
- `blaze_actions/tests/artifact_test.rs`: 161 `test_get_filename`

**1 × `S-MOVE-RULES`**: "needs util/FileType, which no crate below blaze_actions has (blaze_packages and blaze_rules each carry one; neither is a dependency of this crate)"
  
Evidence / note: exists: blaze_rules/src/cpp/cpp_file_types.rs:9 FileType, :307 FileTypeSet (blaze_rules is above blaze_actions: the test moves there)
- `blaze_actions/tests/artifact_test.rs`: 174 `test_is_file_type`

**1 × `S-MOVE-RULES`**: "needs util/FileTypeSet, which no crate below blaze_actions has (blaze_packages and blaze_rules each carry a FileType; neither is a dependency of this crate)"
  
Evidence / note: exists: blaze_rules/src/cpp/cpp_file_types.rs:9 FileType, :307 FileTypeSet (blaze_rules is above blaze_actions: the test moves there)
- `blaze_actions/tests/artifact_test.rs`: 179 `test_is_file_type_set`

**1 × `S-PATHMAPPER`**: "needs a non-noop PathMapper (path mapping is not ported) and tree artifacts from blaze_actions"
  
Evidence / note: path mapping is ported: blaze_actions/src/analysis/actions/stripping_path_mapper.rs:32, blaze_exec/src/actions/path_mapper.rs:18 PathMapper::Mapped
- `blaze_exec/tests/sandbox_helpers_test.rs`: 826 `populate_inputs_and_dirs_to_create_creates_mapped_directories`

**1 × `S-PLTC`**: "needs PACKAGE and a mock file system that throws on stat"
  
Evidence / note: PackageLoadingTestCase exists and Scratch::with_file_system (blaze_sky_loading/src/test_util.rs:50) wraps a FaultInjectingFileSystem
- `blaze_sky_loading/src/tests/bzl_compile_function_test.rs`: 33 `test_io_exception_occurs_during_reading`

**1 × `S-SANDBOXBUILDERS`**: "needs LinuxSandboxCommandLineBuilder (lib/sandbox) and the linux-sandbox binary"
  
Evidence / note: exist: blaze_exec/src/sandbox/linux_sandbox_command_line_builder.rs:27, blaze_exec/src/runtime/process_wrapper.rs:15; the binaries are in the oracle install base. blaze_exec is above blaze_shell: the test moves to blaze_exec/tests
- `blaze_shell/tests/command_using_linux_sandbox_test.rs`: 24 `test_linux_sandboxed_command_echo`

**1 × `S-SANDBOXBUILDERS`**: "needs ProcessWrapper (lib/runtime) and the process-wrapper binary"
  
Evidence / note: exist: blaze_exec/src/sandbox/linux_sandbox_command_line_builder.rs:27, blaze_exec/src/runtime/process_wrapper.rs:15; the binaries are in the oracle install base. blaze_exec is above blaze_shell: the test moves to blaze_exec/tests
- `blaze_shell/tests/command_using_process_wrapper_test.rs`: 24 `test_process_wrapped_command_echo`

**1 × `S-SEMANTICS`**: "needs StarlarkSemantics (Starlark layer)"
  
Evidence / note: exists: blaze_build_config/src/top_level.rs:75 to_starlark_semantics, blaze_starlark/src/semantics.rs:40; the tests move to blaze_build_config
- `blaze_optdefs/src/command/build_language_options.rs`: 1789 `can_get_builder_from_instance`

**1 × `S-SEMANTICS`**: "needs StarlarkSemantics and randomized option/semantics builders (Starlark layer)"
  
Evidence / note: exists: blaze_build_config/src/top_level.rs:75 to_starlark_semantics, blaze_starlark/src/semantics.rs:40; the tests move to blaze_build_config
- `blaze_optdefs/src/command/build_language_options.rs`: 1765 `options_to_semantics`

**1 × `S-SINGLE`**: "SkyFunction.Reset and node rewinding are not ported"
  
Evidence / note: ported: blaze_skyframe/src/tests/rewinding_evaluator_test.rs runs Reset and rewinding; the sibling reason in not_ported.rs says so
- `blaze_skyframe/src/tests/eager_invalidator_test.rs`: 512 `interrupt_during_rewind_parent_already_signaled`

**1 × `S-SINGLE`**: "needs CommandLines.ParamFileActionInput (blaze_actions)"
  
Evidence / note: exists: blaze_actions/src/actions/command_lines.rs:575
- `blaze_exec/tests/local_spawn_runner_test.rs`: 556 `test_param_files`

**1 × `S-SINGLE`**: "needs SpawnAction.Builder.setJarExecutable (not ported in blaze_actions)"
  
Evidence / note: exists: blaze_actions/src/analysis/actions/spawn_action.rs:1320 set_jar_executable
- `blaze_exec/tests/analysis_actions_execute_test.rs`: 837 `test_builder_with_jar_executable_and_parameter_file`

**1 × `S-SINGLE`**: "needs TerminalSizeMonitor (not ported: the terminal width is --terminal_columns)"
  
Evidence / note: exists: blaze_server/src/terminal_size_monitor.rs:27 (blaze_server is above blaze_buildtool: the test moves there or to blaze_buildtool_testing)
- `blaze_buildtool/tests/ui_event_handler_test.rs`: 444 `terminal_size_change_refreshes_progress_bar_with_new_width`

**1 × `S-SINGLE`**: "needs getDirectPrerequisites (BuildViewForTesting.getDirectPrerequisitesForTesting) in the harness"
  
Evidence / note: exists: blaze_sky_top/src/testing/build_view_test_case.rs:2264
- `blaze_sky_top/src/tests/gen_rule_configured_target_test.rs`: 821 `test_tools_are_exec_configuration`

**1 × `S-SINGLE`**: "needs the Starlark layer (Starlark.repr of a Label); str() is covered by starlark_str_* tests"
  
Evidence / note: blaze_starlark exists with Label values; the test belongs in a crate above blaze_cmdline (blaze_starlark or blaze_packages)
- `blaze_cmdline/tests/label_test.rs`: 512 `starlark_str_and_repr`

**1 × `S-SINGLE`**: "needs the profiler (manageProfiles)"
  
Evidence / note: exists: blaze_runtime/src/profiler_init.rs:279 manage_profiles
- `blaze_runtime/src/runtime.rs`: 1565 `manage_profiles`

**1 × `S-SINGLE`**: "needs the starlark-rust print handler integration (Event.makeDebugPrintHandler)"
  
Evidence / note: exists: blaze_packages::build::package_factory::DebugPrintHandler (used at blaze_analysis/src/starlark/starlark_rule_configured_target_util.rs:158)
- `blaze_events/src/event.rs`: 780 `debug_print_handler`

### 3b. `REASON-FALSE` (274)

**24 × `UNWRITTEN`**: "not ported yet: only the external-repository package boundary cases are"
  
Evidence / note: the harness is in this crate (BuildIntegrationTestCase)
- `blaze_buildtool_testing/tests/source_directory_integration_test.rs`: 165 `nothing_modified_does_not_invalidate_action`, 166 `touched_does_not_invalidate_action`, 167 `top_level_file_touched_does_not_invalidate_action`, 168 `top_level_dir_touched_does_not_invalidate_action`, 169 `nested_file_touched_does_not_invalidate_action`, 170 `nested_dir_touched_does_not_invalidate_action`, 171 `top_level_file_deleted_invalidates_action`, 172 `nested_file_deleted_invalidates_action`, 173 `top_level_file_modified_invalidates_action`, 174 `nested_file_modified_invalidates_action`, 175 `top_level_file_added_invalidates_action`, 176 `nested_file_added_invalidates_action`, 177 `empty_dir_added_invalidates_action`, 178 `empty_dir_deleted_invalidates_action`, 179 `empty_dir_replaced_with_empty_file_invalidates_action`, 180 `file_added_to_empty_dir_invalidates_action`, 181 `file_replaced_by_identical_symlink_does_not_invalidate_action`, 182 `file_replaced_by_different_symlink_invalidates_action`, 183 `empty_dir_replaced_with_different_symlink_invalidates_action`, 184 `dangling_symlink_modified_invalidates_action`, 185 `dangling_symlink_replaced_with_file_invalidates_action`, 186 `crossing_package_boundary_fails`, 187 `infinite_symlink_expansion_fails`, 188 `crossing_repo_package_collision_does_not_fail`

**16 × `UNWRITTEN`**: "inspects the StarlarkDefinedAspect or the attribute aspects behind ev.lookup; portable with the .bzl harness of starlark_defs/tests.rs, not ported yet"
  
Evidence / note: the reason says the harness exists (tests.rs:123 build_attribute, :130 get_rule_class)
- `blaze_packages/src/starlark_defs/tests_ignored.rs`: 64 `test_label_list_with_aspects`, 69 `test_label_with_aspects`, 74 `test_attr_with_aspect_requiring_aspects_stack_of_required_aspects`, 79 `test_attr_with_aspect_requiring_aspects_aspect_required_by_multiple_aspects`, 84 `test_attr_with_aspect_requiring_aspects_aspect_required_by_multiple_aspects2`, 89 `test_attr_with_aspect_requiring_aspects_require_existing_aspect_passed`, 94 `test_aspect_extra_deps`, 99 `test_aspect_parameter`, 104 `test_aspect_parameter_with_default_value`, 109 `test_aspect_parameter_not_require_values`, 114 `test_aspect_parameter_and_extra_deps`, 119 `test_aspect_add_toolchain`, 311 `fancy_exports`, 450 `test_aspect_with_valid_toolchains_aspects_parses_correctly`, 455 `test_aspect_with_wildcard_toolchains_aspects_parses_correctly`, 460 `toolchains_aspects_default_empty_list`

**15 × `UNWRITTEN`**: "inspects the RuleClass behind ev.lookup (getRuleClass); portable with the .bzl harness of starlark_defs/tests.rs (get_rule_class), not ported yet"
  
Evidence / note: the reason says the harness exists (tests.rs:123 build_attribute, :130 get_rule_class)
- `blaze_packages/src/starlark_defs/tests_ignored.rs`: 19 `built_in_attributes_are_not_starlark_defined`, 24 `test_implicit_args_attribute`, 166 `test_rule_doc`, 176 `test_rule_add_attribute`, 181 `test_output_to_genfiles`, 186 `test_rule_add_multiple_attributes`, 191 `test_rule_attribute_flag`, 196 `test_rule_outputs`, 216 `test_rule_label_default_value`, 221 `test_int_default_value`, 236 `test_rule_inherits_base_rule_attributes`, 341 `test_rule_add_toolchain_duplicate`, 346 `test_rule_add_exec_group`, 351 `test_rule_ordered_requirements`, 517 `extend_rule_exec_groups_overwritten`

**12 × `UNWRITTEN`**: "inspects the built Attribute (buildAttribute); portable with the .bzl harness of starlark_defs/tests.rs (build_attribute), not ported yet"
  
Evidence / note: the reason says the harness exists (tests.rs:123 build_attribute, :130 get_rule_class)
- `blaze_packages/src/starlark_defs/tests_ignored.rs`: 39 `test_attr_with_list`, 44 `test_attr_single_file_with_list`, 49 `test_attr_with_providers`, 54 `test_attr_with_providers_one_empty`, 59 `test_attr_with_providers_list`, 124 `test_attr_allowed_rule_classes_specific_rule_classes`, 129 `test_attr_default_value`, 134 `test_label_attr_default_value_as_string`, 139 `test_attr_cfg_target_string`, 144 `test_attr_cfg_target_object`, 149 `test_attr_cfg_none`, 156 `test_attr_doc`

**10 × `UNWRITTEN`**: "not ported yet: the engine ports Reset and rewinding (see rewinding_evaluator_test.rs); this case needs incremental builds, aborted evaluations or concurrent parents in that harness"
  
Evidence / note: the reason says the engine supports it; the cases are not written on rewinding_evaluator_test.rs
- `blaze_skyframe/src/tests/not_ported.rs`: 185 `reset_self_only_single_dep_incremental_build` (working tree: test gone), 194 `reset_self_only_extra_dep_missing_after_reset_initial_build` (working tree: test gone), 203 `reset_self_only_extra_dep_missing_after_reset_incremental_build` (working tree: test gone), 212 `reset_self_only_evaluation_aborted` (working tree: test gone), 219 `two_parents_rewind_same_dep_marked_dirty_once` (working tree: test gone), 226 `two_parents_rewind_same_dep_marked_dirty_twice` (working tree: test gone), 235 `two_parents_rewind_same_dep_dep_evaluates_to_error_after_rewind` (working tree: test gone), 244 `dep_with_done_parent_evaluates_to_error_after_rewind_reverse_transitive_closure_deleted` (working tree: test gone), 253 `evaluation_aborted_with_rewound_node_on_invalidation_path_dirty` (working tree: test gone), 262 `evaluation_aborted_with_rewound_node_on_invalidation_path_inflight` (working tree: test gone)

**9 × `UNWRITTEN`**: "not ported yet: instantiates a RuleClass built in the test with RuleClass.createRule on a Package.Builder (RuleClassTest.createRule over packageFactory.newPackageBuilder); no BUILD file is loaded, so blaze_sky_loading's PACKAGE harness does not apply, and this module has no Package.Builder fixture (tests/package_builder_test.rs builds one with Package::new_package_builder)"
  
Evidence / note: the fixture named exists (blaze_packages/tests/package_builder_test.rs)
- `blaze_packages/src/rule_class/tests.rs`: 375 `test_copy_and_override_attribute`, 379 `test_copy_and_override_attribute_mandatory_missing`, 586 `test_package_metadata_alternate_name`, 600 `test_duplicated_deps`, 604 `test_create_rule`, 608 `test_implicit_outputs`, 612 `test_computed_default`, 616 `test_outputs_are_ordered`, 620 `test_order_independent_attribute`

**9 × `UNWRITTEN`**: "not ported yet: the rule comes from a BUILD file (Java scratchRule with //test_defs:foo_binary.bzl or genrule), so the test belongs on blaze_sky_loading's PackageLoadingTestCase, which this crate cannot depend on; nothing else blocks it"
  
Evidence / note: to be written in blaze_sky_loading on PackageLoadingTestCase
- `blaze_packages/src/attribute/tests_mappers.rs`: 52 `test_get_possible_values_direct_attribute`, 56 `test_get_possible_values_configurable_attribute`, 149 `test_visitation_configurable_attribute`, 205 `test_get_attribute`, 209 `test_configurability_check`, 213 `test_visit_labels`, 217 `test_get_configurability_keys`, 221 `test_get_merged_values`, 225 `test_merged_values_with_concatenated_selects`

**7 × `UNWRITTEN`**: "not ported yet: only the cc_configure flag case is"
  
Evidence / note: the harness is in this crate (BuildIntegrationTestCase)
- `blaze_buildtool_testing/tests/starlark_repository_integration_test.rs`: 115 `test_starlark_local_repository`, 116 `test_starlark_symlink_file_from_repository`, 117 `test_starlark_repository_template`, 118 `test_starlark_repository_name`, 119 `test_starlark_repository_cannot_override_built_in_attribute`, 120 `test_call_repository_rule_from_build_file`, 121 `test_package_and_repository_name_functions_in_external_repository`

**6 × `UNWRITTEN`**: "BuildInfoFileWriteAction.execute is in blaze_exec (src/analysis/actions/build_info_file_write_action.rs), which depends on this crate; its JUnit tests are not ported there yet"
  
Evidence / note: nothing missing: the tests are to be written in blaze_exec (build_info_file_write_action.rs is there)
- `blaze_actions/tests/build_info_file_write_action_test.rs`: 185 `execute_writes_to_output_file`, 191 `key_missing_template_partially_expanded`, 236 `wrong_key_read_exception_thrown`, 242 `callback_return_value_invalid_type_exception_thrown`, 248 `callback_return_dict_contains_invalid_type_exception_thrown`, 254 `callback_fails_exception_thrown`

**4 × `UNWRITTEN`**: "inspects Java values behind ev.lookup (StarlarkProvider key and schema, StructImpl provider and field names, Depset); not ported yet"
  
Evidence / note: names no blocker ("not ported yet"); ten of the fourteen run under the same name in starlark_defs/provider.rs:1675-1961 (those rows are marked DUP in manual.py)
- `blaze_packages/src/starlark_defs/tests_ignored.rs`: 251 `test_struct_creation`, 256 `test_struct_concatenation_field_names`, 261 `test_depset_good_composite_item`, 316 `multiple_top_levels`

**4 × `UNWRITTEN`**: "not ported yet: adds rules of a test-only test rule class (FAUX_TEST_CLASS) to a Package.Builder and calls buildPartial(); no BUILD file is loaded, so blaze_sky_loading's PACKAGE harness does not apply; to be written on the builder fixture of tests/package_builder_test.rs (new_builder)"
  
Evidence / note: the fixture named exists (blaze_packages/tests/package_builder_test.rs)
- `blaze_packages/tests/package_loading_tests.rs`: 35 `test_build_partial_populates_implicit_test_suite_ignores_manual_tests`, 42 `test_build_partial_populates_implicit_test_suite_value_only_for_requested_tags`, 51 `test_build_partial_populates_implicit_test_suites_matching_tags`, 58 `test_build_partial_populates_implicit_test_suite_value_idempotently`

**3 × `UNWRITTEN`**: "not ported yet: evaluates a PackageValue key and reports cycles with CyclesReporter (BzlLoadCycleReporter, BzlmodRepoCycleReporter)"
  
Evidence / note: names no blocker ("not ported yet")
- `blaze_repo_rules/tests/module_extension_resolution_test.rs`: 1958 `test_report_repo_and_bzl_cycles_circular_ext_repos_ctx_read`, 1963 `test_report_repo_and_bzl_cycles_circular_ext_repos_load_in_def_file`, 1968 `test_report_repo_and_bzl_cycles_ext_repo_load_self_cycle`

**2 × `UNWRITTEN`**: "execution is in blaze_exec, which depends on this crate; output permissions of a ParameterFileWriteAction are not tested there yet (the FileWriteAction ones are: tests/analysis_actions_execute_test.rs test_can_write_executable_file)"
  
Evidence / note: nothing missing: the test is to be written in blaze_exec tests/analysis_actions_execute_test.rs
- `blaze_actions/tests/param_file_write_action_test.rs`: 192 `test_non_executable_output`, 198 `test_executable_output`

**2 × `UNWRITTEN`**: "execution is in blaze_exec, which depends on this crate; this case is not ported there (tests/analysis_actions_execute_test.rs has only the not-executable failure)"
  
Evidence / note: nothing missing: the test is to be written in blaze_exec tests/analysis_actions_execute_test.rs
- `blaze_actions/tests/executable_symlink_action_test.rs`: 170 `test_simple`, 175 `test_fail_if_input_is_not_a_file`

**2 × `UNWRITTEN`**: "not ported yet: body (the mock rules_java is in the harness)"
- `blaze_sky_top/src/tests/filegroup_configured_target_test.rs`: 169 `output_group_source_jars_extracts_transitive_sources`, 174 `output_group_direct_source_jars_extracts_direct_sources`

**2 × `UNWRITTEN`**: "not ported yet: calls RuleFactory.createAndAddRule on a Package.Builder made by PackageFactory.newPackageBuilder, with attribute values from a Java map and a dummy call stack; no BUILD file is loaded, so blaze_sky_loading's PACKAGE harness does not apply; to be written on the builder fixture of tests/package_builder_test.rs (new_builder) with the genrule class of Bazel's rule class provider"
  
Evidence / note: the fixture named exists (blaze_packages/tests/package_builder_test.rs)
- `blaze_packages/tests/package_loading_tests.rs`: 12 `test_create_rule`, 19 `test_output_file_not_equal_dot`

**2 × `UNWRITTEN`**: "not ported yet: needs only the RuleClass builder (RuleClassTest.createRuleClassA / createRuleClassB); no package or rule instance is involved"
  
Evidence / note: the fixture named exists (blaze_packages/tests/package_builder_test.rs)
- `blaze_packages/src/rule_class/tests.rs`: 592 `test_rule_class_basics`, 596 `test_rule_class_inheritance`

**1 × `MISTRANSCRIBED`**: "fails at the pin: the expected text lacks the blank lines FlagSetFunction.supportedConfigsDesc writes after the first line and before "This policy is defined" (the oracle prints them: scripts/config/compare case fs-scl-missing)"
  
Evidence / note: the reason is false: the Java test at the pin has the blank lines (FlagSetFunctionTest.java:1452 and :1456, inside the text block of lines 1450-1458); the Rust expected string (flag_set_function_test.rs:957-961) dropped them. With the Java text the test agrees with FlagSetFunction.supportedConfigsDesc (FlagSetFunction.java:689,704)
- `blaze_sky_top/src/tests/flag_set_function_test.rs`: 932 `clear_user_documentation_of_valid_configs`

**1 × `SLOW`**: "takes 20 seconds (the script sleeps 20s); run with --ignored"
  
Evidence / note: slow is not a reason: Java runs CommandTest/InterruptibleTest with the 20 s sleep
- `blaze_shell/tests/interruptible_test.rs`: 79 `uninterruptible_command_runs_to_completion`

**1 × `UNWRITTEN`**: "asserts through a GlobCache built in the test on the package directory (Java new GlobCache(...).globUnsorted(include, exclude, FILES_AND_DIRS, true)); a unit test of build/glob_cache.rs, not of package loading"
  
Evidence / note: nothing missing; the test is to be written where the reason says
- `blaze_packages/src/build/loading_tests.rs`: 15 `test_recursive_glob`

**1 × `UNWRITTEN`**: "builds a piece directly with PackagePiece.ForBuildFile.newBuilder and a test PackageSettings / rule class provider; not ported yet (the piece builders are covered through EVAL_MACRO and PACKAGE above)"
- `blaze_sky_loading/src/tests/eval_macro_function_test.rs`: 644 `package_piece_for_build_file_builder_basic_functionality`

**1 × `UNWRITTEN`**: "builds a piece directly with PackagePiece.ForMacro.newBuilder and a hand-made MacroInstance; not ported yet (the piece builders are covered through EVAL_MACRO and PACKAGE above)"
- `blaze_sky_loading/src/tests/eval_macro_function_test.rs`: 649 `package_piece_for_macro_builder_basic_functionality`

**1 × `UNWRITTEN`**: "inspects the MacroFunction object behind ev.lookup (getName, getDocumentation, getMacroClass attributes); portable with the .bzl harness of starlark_defs/tests.rs, not ported yet"
  
Evidence / note: the reason says the harness exists (tests.rs:123 build_attribute, :130 get_rule_class)
- `blaze_packages/src/starlark_defs/tests_ignored.rs`: 29 `test_symbolic_macro_macro_function_api`

**1 × `UNWRITTEN`**: "not ported yet: asserts the lockfile's recorded inputs (RepoRecordedInput.WithValue of a RecordedRepoMapping)"
- `blaze_repo_rules/tests/module_extension_resolution_test.rs`: 944 `labels_passed_on_to_repo_rule`

**1 × `UNWRITTEN`**: "not ported yet: body (asserts the AssertionError of the fail-fast handler; the mock rules_cc is in the harness)"
- `blaze_sky_top/src/tests/filegroup_configured_target_test.rs`: 179 `test_error_for_illegal_output_group`

**1 × `UNWRITTEN`**: "not ported yet: compares the facts Dict with a Java map of Starlark values (StarlarkInt, StarlarkFloat, StarlarkList, Dict)"
- `blaze_repo_rules/tests/module_extension_resolution_test.rs`: 2864 `facts_supported_types`

**1 × `UNWRITTEN`**: "not ported yet: constructs a Rule directly (new Rule(pkg, label, ruleClass, location, null)) for every rule class of the provider and checks the attributes of test rules; no BUILD file is loaded, so blaze_sky_loading's PACKAGE harness does not apply; to be written on the builder fixture of tests/package_builder_test.rs (new_builder)"
  
Evidence / note: the fixture named exists (blaze_packages/tests/package_builder_test.rs)
- `blaze_packages/tests/package_loading_tests.rs`: 26 `test_test_rules`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.createShellWithLazyArgs"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1062 `create_shell_with_lazy_args`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.createSpawnAction_progressMessageWithSubstitutions"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 707 `create_spawn_action_progress_message_with_substitutions`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.multipleResolveCommandScripts_noConflict"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 817 `multiple_resolve_command_scripts_no_conflict`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.resolveCommandScript"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 812 `resolve_command_script`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.resolveCommandScript_namingNotDependantOnCommand"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 822 `resolve_command_script_naming_not_dependant_on_command`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputationWithExpander_constantForDirAddJoined"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1174 `starlark_custom_command_line_key_computation_with_expander_constant_for_dir_add_joined`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputationWithExpander_constantForDirWithNestedSet"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1147 `starlark_custom_command_line_key_computation_with_expander_constant_for_dir_with_nested_set`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputationWithExpander_differentExpansion"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1157 `starlark_custom_command_line_key_computation_with_expander_different_expansion`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputationWithExpander_differentExpansionNoMapEach"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1162 `starlark_custom_command_line_key_computation_with_expander_different_expansion_no_map_each`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputationWithExpander_equivalentMapEach_sameKey"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1137 `starlark_custom_command_line_key_computation_with_expander_equivalent_map_each_same_key`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputationWithExpander_extraFileInExpansionNoMapEach"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1167 `starlark_custom_command_line_key_computation_with_expander_extra_file_in_expansion_no_map_each`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputationWithExpander_mapEachConstantForDir"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1142 `starlark_custom_command_line_key_computation_with_expander_map_each_constant_for_dir`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputationWithExpander_mapEachFailsForDir"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1152 `starlark_custom_command_line_key_computation_with_expander_map_each_fails_for_dir`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_artifactVsPathStringInAdd"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1222 `starlark_custom_command_line_key_computation_artifact_vs_path_string_in_add`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_artifactVsPathStringInAddAllDepset"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1237 `starlark_custom_command_line_key_computation_artifact_vs_path_string_in_add_all_depset`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_artifactVsPathStringInAddAllDepsetMapEach"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1242 `starlark_custom_command_line_key_computation_artifact_vs_path_string_in_add_all_depset_map_each`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_artifactVsPathStringInAddAllList"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1232 `starlark_custom_command_line_key_computation_artifact_vs_path_string_in_add_all_list`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_artifactVsPathStringInAddAllListMapEach"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1249 `starlark_custom_command_line_key_computation_artifact_vs_path_string_in_add_all_list_map_each`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_artifactVsPathStringInAddFormatted"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1227 `starlark_custom_command_line_key_computation_artifact_vs_path_string_in_add_formatted`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_artifactVsPathStringMapEachWithUniquify"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1255 `starlark_custom_command_line_key_computation_artifact_vs_path_string_map_each_with_uniquify`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_differentArg"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1132 `starlark_custom_command_line_key_computation_different_arg`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_differentMapEach"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1127 `starlark_custom_command_line_key_computation_different_map_each`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_inconsequentialChangeToStarlarkSemantics"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1179 `starlark_custom_command_line_key_computation_inconsequential_change_to_starlark_semantics`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_labelDepsetVsMixedList"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1217 `starlark_custom_command_line_key_computation_label_depset_vs_mixed_list`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_labelVsString"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1212 `starlark_custom_command_line_key_computation_label_vs_string`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_listOfLabels_repoMappingChanges_notRelevant"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1199 `starlark_custom_command_line_key_computation_list_of_labels_repo_mapping_changes_not_relevant`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_listOfLabels_repoMappingChanges_relevant"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1194 `starlark_custom_command_line_key_computation_list_of_labels_repo_mapping_changes_relevant`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_nestedSetOfLabels_repoMappingChanges_relevant"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1205 `starlark_custom_command_line_key_computation_nested_set_of_labels_repo_mapping_changes_relevant`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_singleLabel_repoMappingChanges_notRelevant"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1189 `starlark_custom_command_line_key_computation_single_label_repo_mapping_changes_not_relevant`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.starlarkCustomCommandLineKeyComputation_singleLabel_repoMappingChanges_relevant"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1184 `starlark_custom_command_line_key_computation_single_label_repo_mapping_changes_relevant`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testAdvertisedProviders"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 882 `test_advertised_providers`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testArgsAddAll"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1007 `test_args_add_all`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testArgsAddAllWithMapEach"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1012 `test_args_add_all_with_map_each`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testArgsAddInvalidTypesForArgAndValues"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1032 `test_args_add_invalid_types_for_arg_and_values`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testArgsAddJoined"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1027 `test_args_add_joined`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testArgsApparentRepoLabel"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1077 `test_args_apparent_repo_label`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testArgsCanonicalRepoLabel"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1072 `test_args_canonical_repo_label`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testArgsMainRepoLabel"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1067 `test_args_main_repo_label`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testArgsScalarAdd"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 997 `test_args_scalar_add`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testArgsScalarAddThrowsWithVectorArg"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1002 `test_args_scalar_add_throws_with_vector_arg`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testArtifactPath"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 687 `test_artifact_path`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testArtifactShortPath"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 692 `test_artifact_short_path`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testBadlySpecifiedProvides"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 897 `test_badly_specified_provides`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testBinDirPath"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 952 `test_bin_dir_path`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testBuiltInFunctionAsRuleImplementation"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 992 `test_built_in_function_as_rule_implementation`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testCallDirectoryExpanderWithWrongType"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1285 `test_call_directory_expander_with_wrong_type`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testCodeCoverageConfigurationAccess"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 967 `test_code_coverage_configuration_access`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testConfigurationField_doesNotChangeFragmentAccess"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1092 `test_configuration_field_does_not_change_fragment_access`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testConfigurationField_invalidAttributeType"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1117 `test_configuration_field_invalid_attribute_type`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testConfigurationField_invalidFieldName"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1097 `test_configuration_field_invalid_field_name`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testConfigurationField_invalidFragment"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1087 `test_configuration_field_invalid_fragment`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testConfigurationField_invalidVisibility"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1102 `test_configuration_field_invalid_visibility`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testConfigurationField_starlarkSplitTransitionProhibited"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1082 `test_configuration_field_starlark_split_transition_prohibited`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testCreateActionWithDepsetInput"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 712 `test_create_action_with_depset_input`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testCreateFileAction"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 747 `test_create_file_action`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testCreateSpawnActionArgumentsBadExecutable"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 717 `test_create_spawn_action_arguments_bad_executable`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testCreateSpawnActionArgumentsWithCommand"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 697 `test_create_spawn_action_arguments_with_command`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testCreateSpawnActionArgumentsWithExecutable"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 702 `test_create_spawn_action_arguments_with_executable`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testCreateSpawnActionBadGenericArg"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 732 `test_create_spawn_action_bad_generic_arg`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testCreateSpawnActionCreatesSpawnAction"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 682 `test_create_spawn_action_creates_spawn_action`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testCreateSpawnActionEnvAndExecInfo"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 722 `test_create_spawn_action_env_and_exec_info`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testCreateSpawnActionEnvAndExecInfo_withWorkerKeyMnemonic"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 727 `test_create_spawn_action_env_and_exec_info_with_worker_key_mnemonic`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testCreateSpawnActionWithToolAttribute"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 737 `test_create_spawn_action_with_tool_attribute`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testCreateSpawnActionWithToolAttributeIgnoresToolsInInputs"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 742 `test_create_spawn_action_with_tool_attribute_ignores_tools_in_inputs`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testCtxStructFieldsCustomErrorMessages"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 947 `test_ctx_struct_fields_custom_error_messages`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testDeclareSharedArtifactIsPrivateAPI"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1290 `test_declare_shared_artifact_is_private_api`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testDeclareSharedArtifact_differentFileRoot"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1300 `test_declare_shared_artifact_different_file_root`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testDeclaredProviders"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 877 `test_declared_providers`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testDeclaredProvidersAliasTarget"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 907 `test_declared_providers_alias_target`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testDeclaredProvidersFileTarget"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 922 `test_declared_providers_file_target`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testDeclaredProvidersInOperator"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 927 `test_declared_providers_in_operator`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testDeclaredProvidersInOperatorInvalidKey"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 932 `test_declared_providers_in_operator_invalid_key`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testDeclaredProvidersInvalidKey"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 917 `test_declared_providers_invalid_key`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testDeclaredProvidersWrongKey"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 912 `test_declared_providers_wrong_key`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testDefaultProvider"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 852 `test_default_provider`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testDefaultProviderInStruct"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 857 `test_default_provider_in_struct`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testDefaultProviderOnFileTarget"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 862 `test_default_provider_on_file_target`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testDefaultProviderProvidedImplicitly"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 867 `test_default_provider_provided_implicitly`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testDefaultProviderUnknownFields"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 872 `test_default_provider_unknown_fields`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testDefinedMakeVariable"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 962 `test_defined_make_variable`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testDirectoryExpansionInArgs"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1280 `test_directory_expansion_in_args`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testDirectoryInArgs"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1265 `test_directory_in_args`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testDirectoryInArgsExpandDirectories"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1270 `test_directory_in_args_expand_directories`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testDirectoryInScalarArgsFails"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1275 `test_directory_in_scalar_args_fails`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testDisablingRunfilesSymlinkChecksIsPrivateAPI"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1295 `test_disabling_runfiles_symlink_checks_is_private_api`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testEmptyAction"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 752 `test_empty_action`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testEmptyActionWithExtraAction"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 757 `test_empty_action_with_extra_action`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testEmptyLabelListTypeAttrInCtx"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 957 `test_empty_label_list_type_attr_in_ctx`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testExpandLocation"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 762 `test_expand_location`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testExpandLocationWithDollarSignsAndCurlys"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 777 `test_expand_location_with_dollar_signs_and_curlys`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testExpandLocationWithShortPaths"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 772 `test_expand_location_with_short_paths`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testExpandLocationWithShortPathsIsPrivateAPI"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 767 `test_expand_location_with_short_paths_is_private_api`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testExpandedLocationWithSingleFileDifferentFromExecutable"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 782 `test_expanded_location_with_single_file_different_from_executable`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testExpandedLocationsWithMultipleFilesAndExecutable"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 787 `test_expanded_locations_with_multiple_files_and_executable`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testFilesForFileConfiguredTarget"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 942 `test_files_for_file_configured_target`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testFilesForRuleConfiguredTarget"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 847 `test_files_for_rule_configured_target`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testFilesToRunInActionsRun"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1107 `test_files_to_run_in_actions_run`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testFilesToRunInActionsTools"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1112 `test_files_to_run_in_actions_tools`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testGlobInImplicitOutputs"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 977 `test_glob_in_implicit_outputs`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testHashableProviders"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1305 `test_hashable_providers`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testImplicitOutputsFromGlob"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 987 `test_implicit_outputs_from_glob`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testLacksAdvertisedBuiltinProvider"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 892 `test_lacks_advertised_builtin_provider`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testLacksAdvertisedDeclaredProvider"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 887 `test_lacks_advertised_declared_provider`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testLazyArgIllegalFormatString"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1037 `test_lazy_arg_illegal_format_string`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testLazyArgMapEachReturnsNone"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1052 `test_lazy_arg_map_each_returns_none`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testLazyArgMapEachReturnsWrongType"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1057 `test_lazy_arg_map_each_returns_wrong_type`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testLazyArgMapEachThrowsError"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1047 `test_lazy_arg_map_each_throws_error`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testMapEachAcceptsBuiltinFunction"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1042 `test_map_each_accepts_builtin_function`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testNoStackTraceOnInterrupt"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 972 `test_no_stack_trace_on_interrupt`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testNoSuchProviderErrorMessage"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 842 `test_no_such_provider_error_message`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testNsetContainsList"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 832 `test_nset_contains_list`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testOmitIfEmpty"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1017 `test_omit_if_empty`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testPrintArgs"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1260 `test_print_args`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testResolveCommandExecutionRequirements"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 807 `test_resolve_command_execution_requirements`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testResolveCommandExpandLocations"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 802 `test_resolve_command_expand_locations`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testResolveCommandInputs"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 797 `test_resolve_command_inputs`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testResolveCommandMakeVariables"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 792 `test_resolve_command_make_variables`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testResolveTools"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 827 `test_resolve_tools`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testReturnNonExportedProvider"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 937 `test_return_non_exported_provider`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testRuleFromBzlFile"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 982 `test_rule_from_bzl_file`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testSingleDeclaredProvider"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 902 `test_single_declared_provider`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testStarlarkCustomCommandLineKeyComputation"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1122 `test_starlark_custom_command_line_key_computation`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testStarlarkFunctionAmbiguousArguments"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 677 `test_starlark_function_ambiguous_arguments`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testStarlarkFunctionKwArgs"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 662 `test_starlark_function_kw_args`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testStarlarkFunctionPosArgs"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 657 `test_starlark_function_pos_args`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testStarlarkFunctionTooFewArguments"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 667 `test_starlark_function_too_few_arguments`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testStarlarkFunctionTooManyArguments"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 672 `test_starlark_function_too_many_arguments`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testStructPlusArtifactErrorMessage"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 837 `test_struct_plus_artifact_error_message`

**1 × `UNWRITTEN`**: "not ported: StarlarkRuleImplementationFunctionsTest.testUniquify"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`: 1022 `test_uniquify`

**1 × `UNWRITTEN`**: "not ported: TestActionBuilderTest.testCommandLineBuiltForTestExecutionOS"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/test_action_builder_test.rs`: 1071 `test_command_line_built_for_test_execution_os`

**1 × `UNWRITTEN`**: "not ported: TestActionBuilderTest.testCommandLineBuiltForTestExecutionOS_withExecutionInfo"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/test_action_builder_test.rs`: 1076 `test_command_line_built_for_test_execution_os_with_execution_info`

**1 × `UNWRITTEN`**: "not ported: TestActionBuilderTest.testNonExecutableCoverageReportGenerator"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/test_action_builder_test.rs`: 1061 `test_non_executable_coverage_report_generator`

**1 × `UNWRITTEN`**: "not ported: TestActionBuilderTest.testRunUnderConfiguredForTestExecPlatform"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/test_action_builder_test.rs`: 1066 `test_run_under_configured_for_test_exec_platform`

**1 × `UNWRITTEN`**: "not ported: TestActionBuilderTest.testRunfilesMappingCached"
  
Evidence / note: names no blocker; the file already runs other cases on BuildViewTestCase::with_rule_context_eval
- `blaze_sky_top/src/tests/test_action_builder_test.rs`: 404 `test_runfiles_mapping_cached`

**1 × `UNWRITTEN`**: "unit test of PackageFactory.checkBuildSyntax's glob pattern extraction on a parsed file; the port is blaze_starlark::syntax (dot_bazel.rs) and its test belongs to that crate"
  
Evidence / note: nothing missing; the test is to be written where the reason says
- `blaze_packages/src/build/loading_tests.rs`: 19 `test_glob_pattern_extractor`

### 3c. `NO-REASON` (0)

No `#[ignore]` without a string at `2e043e0` (every one of the 1,374 attributes has a reason; the 8 inside macros take theirs from the macro or its arguments).

## 4. `NOT-APPLICABLE` proposals in full (170; root rules)

The Java column is the test whose lines show why (path:line at the pin). "not found" means the cheap lookup did not find the method; the Rust file names the Java class.

### `NA-JAVA-IGNORED` (22): proposal: not applicable, Java does not run it at the pin (@Ignore, skipIfBazel, assumeTrue); root rules

| Rust test | Java test (path:line) | Why (stated reason) |
| --- | --- | --- |
| `blaze_bep/src/runtime/synchronized_output_stream.rs:240` `test_handles_arbitrary_binary_data_correctly` | SynchronizedOutputStreamTest.testHandlesArbitraryBinaryDataCorrectly (.../lib/runtime/SynchronizedOutputStreamTest.java:108) | @Ignore in Java: b/154242266 - BES doesn't handle binary stdout/err correctly |
| `blaze_bep/tests/build_event_streamer_test.rs:979` `concurrency_benchmark` | not found | @Ignore in Java: ad-hoc benchmark |
| `blaze_buildtool_testing/tests/source_directory_integration_test.rs:193` `empty_dir_replaced_with_identical_symlink_does_not_invalidate_action` | SourceDirectoryIntegrationTest.emptyDirReplacedWithIdenticalSymlink_doesNotInvalidateAction (.../lib/skyframe/SourceDirectoryIntegrationTest.java:207) | @Ignore("TODO(#25834)") in Java at the pin |
| `blaze_bzlmod/tests/module_file_globals_test.rs:542` `test_local_path_override` | ModuleFileFunctionTest.testLocalPathOverride (.../lib/bazel/bzlmod/ModuleFileFunctionTest.java:806) | b/389163906 - figure out how to convert this class to BuildViewTestCase; the presence of the many builtin modules in the default AnalysisMock makes it very hard |
| `blaze_bzlmod/tests/module_file_globals_test.rs:546` `test_command_line_module_overrides` | ModuleFileFunctionTest.testCommandLineModuleOverrides (.../lib/bazel/bzlmod/ModuleFileFunctionTest.java:845) | b/389163906 - figure out how to convert this class to BuildViewTestCase; the presence of the many builtin modules in the default AnalysisMock makes it very hard |
| `blaze_bzlmod/tests/module_file_globals_test.rs:952` `test_builtin_modules_for_builtin_modules` | ModuleFileFunctionTest.testBuiltinModules_forBuiltinModules (.../lib/bazel/bzlmod/ModuleFileFunctionTest.java:1625) | b/389163906 - figure out how to convert this class to BuildViewTestCase; the presence of the many builtin modules in the default AnalysisMock makes it very hard |
| `blaze_bzlmod_model/tests/discovery_test.rs:907` `test_local_path_override` | DiscoveryTest.testLocalPathOverride (.../lib/bazel/bzlmod/DiscoveryTest.java:679) | @Ignore in Java (b/389163906); also needs ModuleFileFunction (Starlark) and a local_path_override fetch |
| `blaze_bzlmod_model/tests/discovery_test.rs:911` `test_builtin_modules_for_root` | DiscoveryTest.testBuiltinModules_forRoot (.../lib/bazel/bzlmod/DiscoveryTest.java:728) | @Ignore in Java (b/389163906); also needs ModuleFileFunction (Starlark) for builtin modules |
| `blaze_repo_fetch/tests/http_connector_test.rs:195` `socket_timeout_retries` | not found | Deactivated in Bazel due to https://github.com/bazelbuild/bazel/issues/9380 (@Ignore) |
| `blaze_repo_fetch/tests/http_downloader_test.rs:446` `download_from2_urls_first_socket_timeout_on_body_read_second_ok` | HttpDownloaderTest.downloadFrom2UrlsFirstSocketTimeoutOnBodyReadSecondOk (.../lib/bazel/repository/downloader/HttpDownloaderTest.java:413) | b/182150157 (ignored in the Java test too) |
| `blaze_repo_fetch/tests/http_downloader_test.rs:474` `download_from2_urls_both_socket_timeout_during_body_read` | HttpDownloaderTest.downloadFrom2UrlsBothSocketTimeoutDuringBodyRead (.../lib/bazel/repository/downloader/HttpDownloaderTest.java:482) | b/182150157 (ignored in the Java test too) |
| `blaze_runtime/src/commands/bep.rs:3941` `test_before_second_command_fully_async_slow_half_close_warning` | BazelBuildEventServiceModuleTest.testBeforeSecondCommand_fullyAsync_slowHalfCloseWarning (.../lib/buildeventservice/BazelBuildEventServiceModuleTest.java:545) | @Ignore("b/246912214") in Java |
| `blaze_runtime/src/commands/bep.rs:3953` `test_before_second_command_fully_async_bes_timeout_slow_half_close_warning` | BazelBuildEventServiceModuleTest.testBeforeSecondCommand_fullyAsync_besTimeout_slowHalfCloseWarning (.../lib/buildeventservice/BazelBuildEventServiceModuleTest.java:570) | @Ignore("b/246912214") in Java |
| `blaze_sky_exec/src/output_checker.rs:871` `test_dirty_actions_batch_stat` | FilesystemValueCheckerTest.testDirtyActionsBatchStat (.../lib/skyframe/FilesystemValueCheckerTest.java:1294) | @Ignore("b/154337187") in Java |
| `blaze_sky_exec/src/output_checker.rs:876` `test_dirty_actions_batch_stat_with_digest` | FilesystemValueCheckerTest.testDirtyActionsBatchStatWithDigest (.../lib/skyframe/FilesystemValueCheckerTest.java:1314) | @Ignore("b/154337187") in Java |
| `blaze_sky_exec/src/output_checker.rs:881` `test_dirty_actions_batch_stat_fallback` | FilesystemValueCheckerTest.testDirtyActionsBatchStatFallback (.../lib/skyframe/FilesystemValueCheckerTest.java:1333) | @Ignore("b/154337187") in Java |
| `blaze_sky_exec/tests/rewinding_test.rs:2816` `generated_header_rewound_lost_in_input_discovery` | RewindingTest.generatedHeaderRewound_lostInInputDiscovery (.../lib/skyframe/rewinding/RewindingTest.java:293) | skipped on Bazel in Java (skipIfBazel: BuildIntegrationTestCase supports no include scanning or header modules on Bazel) |
| `blaze_sky_exec/tests/rewinding_test.rs:2826` `generated_transitive_header_rewound_lost_in_input_discovery` | RewindingTest.generatedTransitiveHeaderRewound_lostInInputDiscovery (.../lib/skyframe/rewinding/RewindingTest.java:305) | skipped on Bazel in Java (skipIfBazel: BuildIntegrationTestCase supports no include scanning or header modules on Bazel) |
| `blaze_sky_exec/tests/rewinding_test.rs:2970` `discovered_cpp_module_lost` | RewindingTest.discoveredCppModuleLost (.../lib/skyframe/rewinding/RewindingTest.java:328) | skipped on Bazel in Java (skipIfBazel: BuildIntegrationTestCase supports no include scanning or header modules on Bazel) |
| `blaze_sky_top/src/tests/test_action_builder_test.rs:1011` `test_target_test_exec_group_inheritance` | TestActionBuilderTest.testTargetTestExecGroupInheritance (.../lib/analysis/test/TestActionBuilderTest.java:972) | Java @Ignore: https://github.com/bazelbuild/bazel/issues/17466 |
| `blaze_skyframe/src/tests/graph_test.rs:520` `test_done_to_dirty_get_batch_edgeless` | GraphTest.testDoneToDirty (.../skyframe/GraphTest.java:390) | Java skips it on the edgeless graph: assumeTrue(shouldTestIncrementality()) |
| `blaze_skyframe/src/tests/graph_test.rs:527` `test_done_to_dirty_get_batch_map_edgeless` | GraphTest.testDoneToDirty (.../skyframe/GraphTest.java:390) | Java skips it on the edgeless graph: assumeTrue(shouldTestIncrementality()) |

### `NA-SERIALIZATION` (51): proposal: not applicable, Skyframe serialization (remote analysis caching, out of scope by the ruling of 2026-11-19; docs/not-ported.md last row); root rules

| Rust test | Java test (path:line) | Why (stated reason) |
| --- | --- | --- |
| `blaze_actions/tests/artifact_root_test.rs:159` `derived_root_serialization_root_matches_designated_likely_root_skips_root_in_serialization` | ArtifactRootTest.derivedRootSerialization_rootMatchesDesignatedLikelyRoot_skipsRootInSerialization (.../lib/actions/ArtifactRootTest.java:175) | needs serialization codecs (not ported: single-process Blaze) |
| `blaze_actions/tests/artifact_test.rs:225` `derived_artifact_codecs` | ArtifactTest.derivedArtifactCodecs (.../lib/actions/ArtifactTest.java:212) | needs serialization codecs (not ported: single-process Blaze) |
| `blaze_actions/tests/artifact_test.rs:229` `source_artifact_codec_recycles_source_artifact_instances` | ArtifactTest.sourceArtifactCodecRecyclesSourceArtifactInstances (.../lib/actions/ArtifactTest.java:298) | needs serialization codecs (not ported: single-process Blaze) |
| `blaze_actions/tests/artifact_test.rs:479` `archived_tree_artifact_codec_round_trips_archived_artifact` | ArtifactTest.archivedTreeArtifact_codec_roundTripsArchivedArtifact (.../lib/actions/ArtifactTest.java:580) | needs serialization codecs (not ported: single-process Blaze) |
| `blaze_actions/tests/executable_symlink_action_test.rs:185` `test_codec` | ExecutableSymlinkActionTest.testCodec (.../lib/actions/ExecutableSymlinkActionTest.java:145) | serialization codecs are not ported |
| `blaze_actions/tests/starlark_custom_command_line_test.rs:289` `serialization_with_formatted_arguments_works` | StarlarkCustomCommandLineTest.serializationWithFormattedArgumentsWorks (.../lib/analysis/starlark/StarlarkCustomCommandLineTest.java:128) | needs serialization codecs (RoundTripping), which are not ported |
| `blaze_actions/tests/symlink_action_test.rs:209` `test_codec` | SymlinkActionTest.testCodec (.../lib/analysis/actions/SymlinkActionTest.java:196) | serialization codecs are not ported |
| `blaze_analysis/src/aspect_value.rs:587` `round_tripping_empty_aspect_parameters_outputs_single_instance` | AspectValueTest.roundTrippingEmptyAspectParameters_outputsSingleInstance (.../lib/analysis/AspectValueTest.java:134) | needs AutoCodec serialization (roundTripMemoized), not ported |
| `blaze_analysis/src/aspect_value.rs:591` `round_tripping_merges_equivalent_aspect_parameters` | AspectValueTest.roundTripping_mergesEquivalentAspectParameters (.../lib/analysis/AspectValueTest.java:147) | needs AutoCodec serialization (roundTripMemoized), not ported |
| `blaze_analysis/src/extra/extra_action_test.rs:217` `test_serialization_round_trip_resets_inputs` | ExtraActionTest.testSerializationRoundTrip_resetsInputs (.../lib/analysis/extra/ExtraActionTest.java:221) | needs action serialization (AutoCodec), not ported |
| `blaze_build_config/tests/build_configuration_value_test.rs:855` `test_codec` | BuildConfigurationValueTest.testCodec (.../lib/analysis/config/BuildConfigurationValueTest.java:677) | needs serialization (SerializationTester and the BuildConfigurationValue codec): serialization is skipped |
| `blaze_build_config/tests/build_configuration_value_test.rs:859` `test_key_codec` | BuildConfigurationValueTest.testKeyCodec (.../lib/analysis/config/BuildConfigurationValueTest.java:687) | needs serialization (SerializationTester and the BuildConfigurationKey codec): serialization is skipped |
| `blaze_build_config/tests/build_options_test.rs:35` `serialization` | BuildOptionsTest.serialization (.../lib/analysis/config/BuildOptionsTest.java:168) | needs serialization (SerializationTester, OptionsChecksumCache) and test-only FragmentOptions class |
| `blaze_build_config/tests/build_options_test.rs:39` `serialize_prime_fails_throws` | BuildOptionsTest.serialize_primeFails_throws (.../lib/analysis/config/BuildOptionsTest.java:198) | needs serialization (ObjectCodecs, OptionsChecksumCache) and test-only FragmentOptions class |
| `blaze_build_config/tests/build_options_test.rs:43` `deserialize_unprimed_cache_throws` | BuildOptionsTest.deserialize_unprimedCache_throws (.../lib/analysis/config/BuildOptionsTest.java:219) | needs serialization (ObjectCodecs, MapBackedChecksumCache) and test-only FragmentOptions class |
| `blaze_build_config/tests/build_options_test.rs:47` `deserialize_primed_cache_returns_primed_instance` | BuildOptionsTest.deserialize_primedCache_returnsPrimedInstance (.../lib/analysis/config/BuildOptionsTest.java:239) | needs serialization (ObjectCodecs, MapBackedChecksumCache) and test-only FragmentOptions class |
| `blaze_cc_features/tests/cc_toolchain_features_test.rs:151` `test_feature_configuration_codec` | CcToolchainFeaturesTest.testFeatureConfigurationCodec (.../lib/rules/cpp/CcToolchainFeaturesTest.java:169) | needs skyframe serialization (SerializationTester) |
| `blaze_cmdline/tests/label_test.rs:529` `test_codec` | LabelTest.testCodec (.../lib/cmdline/LabelTest.java:490) | needs serialization infrastructure (SerializationTester) |
| `blaze_cmdline/tests/package_identifier_test.rs:154` `test_serialization` | PackageIdentifierTest.testSerialization (.../lib/cmdline/PackageIdentifierTest.java:145) | needs serialization infrastructure (SerializationTester) |
| `blaze_cmdline/tests/repository_name_test.rs:121` `test_serialization` | RepositoryNameTest.testSerialization (.../lib/cmdline/RepositoryNameTest.java:128) | needs serialization infrastructure (SerializationTester) |
| `blaze_collect/tests/nested_set_test.rs:344` `shallow_inequality_with_futures` | not found | needs deserialization futures (NestedSet.withFuture); serialization skipped |
| `blaze_collect/tests/nested_set_test.rs:484` `build_interruptibly_propagates_interrupt` | NestedSetTest.buildInterruptibly_propagatesInterrupt (.../lib/collect/nestedset/NestedSetTest.java:399) | needs deserialization futures (NestedSet.withFuture); serialization skipped |
| `blaze_collect/tests/nested_set_test.rs:488` `get_children_interruptibly_propagates_interrupt` | NestedSetTest.getChildrenInterruptibly_propagatesInterrupt (.../lib/collect/nestedset/NestedSetTest.java:409) | needs deserialization futures (NestedSet.withFuture); serialization skipped |
| `blaze_collect/tests/nested_set_test.rs:492` `to_list_interruptibly_propagates_interrupt` | NestedSetTest.toListInterruptibly_propagatesInterrupt (.../lib/collect/nestedset/NestedSetTest.java:417) | needs deserialization futures (NestedSet.withFuture); serialization skipped |
| `blaze_collect/tests/nested_set_test.rs:496` `to_list_interruptibly_propagates_missing_fingerprint_value_exception` | NestedSetTest.toListInterruptibly_propagatesMissingFingerprintValueException (.../lib/collect/nestedset/NestedSetTest.java:425) | needs deserialization futures (NestedSet.withFuture); serialization skipped |
| `blaze_collect/tests/nested_set_test.rs:500` `to_list_with_timeout_propagates_interrupt` | NestedSetTest.toListWithTimeout_propagatesInterrupt (.../lib/collect/nestedset/NestedSetTest.java:437) | needs deserialization futures (NestedSet.withFuture); serialization skipped |
| `blaze_collect/tests/nested_set_test.rs:504` `to_list_with_timeout_propagates_missing_fingerprint_value_exception` | NestedSetTest.toListWithTimeout_propagatesMissingFingerprintValueException (.../lib/collect/nestedset/NestedSetTest.java:447) | needs deserialization futures (NestedSet.withFuture); serialization skipped |
| `blaze_collect/tests/nested_set_test.rs:508` `to_list_with_timeout_times_out` | NestedSetTest.toListWithTimeout_timesOut (.../lib/collect/nestedset/NestedSetTest.java:460) | needs deserialization futures (NestedSet.withFuture); serialization skipped |
| `blaze_collect/tests/nested_set_test.rs:512` `to_list_with_timeout_waits` | NestedSetTest.toListWithTimeout_waits (.../lib/collect/nestedset/NestedSetTest.java:469) | needs deserialization futures (NestedSet.withFuture); serialization skipped |
| `blaze_collect/tests/nested_set_test.rs:516` `is_from_storage_true` | NestedSetTest.isFromStorage_true (.../lib/collect/nestedset/NestedSetTest.java:483) | needs deserialization futures (NestedSet.withFuture); serialization skipped |
| `blaze_collect/tests/nested_set_test.rs:532` `is_ready_from_storage` | NestedSetTest.isReady_fromStorage (.../lib/collect/nestedset/NestedSetTest.java:502) | needs deserialization futures (NestedSet.withFuture); serialization skipped |
| `blaze_collect/tests/nested_set_test.rs:536` `is_ready_from_storage_cancelled` | NestedSetTest.isReady_fromStorage_cancelled (.../lib/collect/nestedset/NestedSetTest.java:512) | needs deserialization futures (NestedSet.withFuture); serialization skipped |
| `blaze_collect/tests/nested_set_test.rs:540` `is_ready_from_storage_failed` | NestedSetTest.isReady_fromStorage_failed (.../lib/collect/nestedset/NestedSetTest.java:519) | needs deserialization futures (NestedSet.withFuture); serialization skipped |
| `blaze_exec/tests/analysis_actions_execute_test.rs:500` `test_codec` | SymlinkActionTest.testCodec (.../lib/analysis/actions/SymlinkActionTest.java:196) | needs the Skyframe serialization framework (SerializationTester) |
| `blaze_optdefs/src/command/build_language_options.rs:1769` `serialization_round_trip` | ConsistencyTest.serializationRoundTrip (.../lib/packages/semantics/ConsistencyTest.java:84) | needs StarlarkSemantics serialization |
| `blaze_optdefs/src/common/regex_filter.rs:440` `codec` | RegexFilterTest.codec (.../lib/util/RegexFilterTest.java:148) | needs the serialization framework (SerializationTester) |
| `blaze_packages/src/package/call_stack.rs:275` `serialization` | CallStackTest.serialization (.../lib/packages/CallStackTest.java:138) | needs serialization codecs (not ported) |
| `blaze_packages/src/starlark_defs/tests_ignored.rs:554` `starlark_rule_function_codec` | StarlarkRuleClassFunctionsTest.starlarkRuleFunctionCodec (.../lib/starlark/StarlarkRuleClassFunctionsTest.java:7205) | needs the Skyframe serialization codecs (RoundTripping) |
| `blaze_sky_exec/src/action_execution_value.rs:616` `serialization` | ActionExecutionValueTest.serialization (.../lib/skyframe/ActionExecutionValueTest.java:135) | out of scope: Skyframe serialization for remote analysis caching (decisions 2026-11-19) |
| `blaze_sky_loading/src/tests/file_function_test.rs:874` `test_serialization` | FileFunctionTest.testSerialization (.../lib/skyframe/FileFunctionTest.java:1092) | serialization is not ported |
| `blaze_sky_loading/src/tests/globs_function_test.rs:495` `test_serialization` | GlobsValueTest.testSerialization (.../lib/skyframe/GlobsValueTest.java:35) | Blaze has no Skyframe serialization (Java SerializationTester, FsUtils.TEST_FILESYSTEM and the GlobsValue.Key codec are not ported) |
| `blaze_sky_top/src/tests/starlark_defined_aspects_test_3.rs:4204` `starlark_defined_aspect_codec` | StarlarkDefinedAspectsTest.starlarkDefinedAspectCodec (.../lib/starlark/StarlarkDefinedAspectsTest.java:10294) | needs serialization (RoundTripping.roundTripWithSkyframe): serialization is skipped |
| `blaze_starlarkdebug/tests/debugger_serialization_test.rs:305` `test_simple_array` | DebuggerSerializationTest.testSimpleArray (.../lib/starlarkdebug/server/DebuggerSerializationTest.java:175) | no Java array reaches Blaze's debugger: no Starlark value is one (DebuggerSerialization.getArrayChildren has no counterpart) |
| `blaze_starlarkdebug/tests/debugger_serialization_test.rs:309` `test_nested_array` | DebuggerSerializationTest.testNestedArray (.../lib/starlarkdebug/server/DebuggerSerializationTest.java:188) | no Java array reaches Blaze's debugger: no Starlark value is one (DebuggerSerialization.getArrayChildren has no counterpart) |
| `blaze_vfs/tests/path_fragment_test.rs:953` `test_codec` | PathFragmentTest.testCodec (.../lib/vfs/PathFragmentTest.java:740) | no serialization infrastructure (SerializationTester) yet |
| `blaze_vfs/tests/path_fragment_test.rs:957` `test_serialization_simple` | PathFragmentTest.testSerializationSimple (.../lib/vfs/PathFragmentTest.java:750) | no serialization infrastructure (RoundTripping) yet |
| `blaze_vfs/tests/path_fragment_test.rs:961` `test_serialization_absolute` | PathFragmentTest.testSerializationAbsolute (.../lib/vfs/PathFragmentTest.java:755) | no serialization infrastructure (RoundTripping) yet |
| `blaze_vfs/tests/path_fragment_test.rs:965` `test_serialization_nested` | PathFragmentTest.testSerializationNested (.../lib/vfs/PathFragmentTest.java:760) | no serialization infrastructure (RoundTripping) yet |
| `blaze_vfs/tests/path_test.rs:4` `serialization_round_trips_equal_object` | PathTest.serialization_roundTripsEqualObject (.../lib/vfs/PathTest.java:31) | no serialization infrastructure (SerializationTester, AutoCodec) yet |
| `blaze_vfs/tests/root_test.rs:145` `test_serialization_simple` | RootTest.testSerialization_simple (.../lib/vfs/RootTest.java:112) | no serialization infrastructure (SerializationTester, RootCodec) yet |
| `blaze_vfs/tests/root_test.rs:149` `test_serialization_likely_popular_root_is_canonicalized` | RootTest.testSerialization_likelyPopularRootIsCanonicalized (.../lib/vfs/RootTest.java:124) | no serialization infrastructure (ObjectCodecs, RootCodec) yet |

### `NA-WINDOWS` (15): proposal: not applicable, needs a Windows host; root rules

| Rust test | Java test (path:line) | Why (stated reason) |
| --- | --- | --- |
| `blaze_bzlmod_model/tests/module_test.rs:87` `get_canonical_repo_name_is_not_a_windows_short_path` | ModuleTest.getCanonicalRepoName_isNotAWindowsShortPath (.../lib/bazel/bzlmod/ModuleTest.java:94) | Windows only (WindowsPathOperations.isShortPath) |
| `blaze_client/tests/startup_options_test.rs:425` `update_configuration_on_windows_with_home` | BazelStartupOptionsTest.UpdateConfigurationOnWindowsWithHome (src/test/cpp/bazel_startup_options_test.cc:198) | Windows only |
| `blaze_client/tests/startup_options_test.rs:430` `update_configuration_on_windows_with_user_profile` | BazelStartupOptionsTest.UpdateConfigurationOnWindowsWithUserProfile (src/test/cpp/bazel_startup_options_test.cc:214) | Windows only |
| `blaze_exec/src/exec/path_canonicalizer_tests.rs:188` `test_absolute_symlink_to_different_drive` | PathCanonicalizerTest.testAbsoluteSymlinkToDifferentDrive (PathCanonicalizerTest.java:88) | Windows only: assumeTrue(OS.getCurrent() == OS.WINDOWS) at PathCanonicalizerTest.java:89; JUnit skips it on Linux |
| `blaze_exec/src/exec/path_canonicalizer_tests.rs:284` `test_distinguish_paths_with_different_drive_letter` | PathCanonicalizerTest.testDistinguishPathsWithDifferentDriveLetter (PathCanonicalizerTest.java:164) | Windows only: assumeTrue(OS.getCurrent() == OS.WINDOWS) at PathCanonicalizerTest.java:165; JUnit skips it on Linux |
| `blaze_options/tests/rc_file_test.rs:875` `bazel_rc_try_import_does_not_fail_for_invalid_posix_path_on_windows` | not found | Windows-only test (PORT: skipped, windows only) |
| `blaze_runtime/src/commands/run.rs:2001` `windows_formatter_format_argv_run_under_requires_sh_executable` | RunCommandLineTest.windowsFormatter_formatArgv_runUnderRequiresShExecutable (.../lib/runtime/commands/RunCommandLineTest.java:41) | WindowsFormatter: PORT skipped, Windows only |
| `blaze_runtime/src/commands/run.rs:2018` `windows_formatter_format_argv_returns_escaped_command_line` | RunCommandLineTest.windowsFormatter_formatArgv_returnsEscapedCommandLine (.../lib/runtime/commands/RunCommandLineTest.java:64) | WindowsFormatter: PORT skipped, Windows only |
| `blaze_runtime/src/commands/run.rs:2039` `windows_formatter_format_argv_run_under_prefix_prepended_to_escaped_command_line` | RunCommandLineTest.windowsFormatter_formatArgv_runUnderPrefixPrependedToEscapedCommandLine (.../lib/runtime/commands/RunCommandLineTest.java:91) | WindowsFormatter: PORT skipped, Windows only |
| `blaze_runtime/src/commands/run.rs:2090` `windows_formatter_format_script_path_command_line_run_under_prefix_prepended_to_escaped_command` | not found | WindowsFormatter: PORT skipped, Windows only |
| `blaze_runtime/src/commands/run.rs:2096` `windows_formatter_format_script_path_command_line_returns_concatenated_escaped_command` | RunCommandLineTest.windowsFormatter_formatScriptPathCommandLine_returnsConcatenatedEscapedCommand (.../lib/runtime/commands/RunCommandLineTest.java:183) | WindowsFormatter: PORT skipped, Windows only |
| `blaze_vfs/tests/path_fragment_windows_test.rs:75` `test_get_relative_windows` | PathFragmentWindowsTest.testGetRelativeWindows (.../lib/vfs/PathFragmentWindowsTest.java:88) | getRelative normalizes its string argument with the host policy (Windows in Java's run) |
| `blaze_vfs/tests/path_fragment_windows_test.rs:84` `test_get_relative_mixed` | PathFragmentWindowsTest.testGetRelativeMixed (.../lib/vfs/PathFragmentWindowsTest.java:98) | getRelative normalizes its string argument with the host policy (Windows in Java's run) |
| `blaze_vfs/tests/path_fragment_windows_test.rs:90` `test_relative_to` | PathFragmentWindowsTest.testRelativeTo (.../lib/vfs/PathFragmentWindowsTest.java:113) | relativeTo(String) creates its argument with the host policy (Windows in Java's run) |
| `blaze_vfs/tests/path_fragment_windows_test.rs:117` `test_get_child_rejects_invalid_base_names` | PathFragmentWindowsTest.testGetChildRejectsInvalidBaseNames (.../lib/vfs/PathFragmentWindowsTest.java:134) | getChild checks the base name with the host policy's separators (Windows in Java's run) |

### `NA-JVM` (76): proposal: not applicable (JVM object model, memory, threads, null, reflection); root rules

| Rust test | Java test (path:line) | Why (stated reason) |
| --- | --- | --- |
| `blaze_actions/tests/artifact_root_test.rs:26` `as_source_root_null_root_fails` | ArtifactRootTest.asSourceRoot_nullRoot_fails (.../lib/actions/ArtifactRootTest.java:52) | Rust has no null; ArtifactRoot.asSourceRoot(null) cannot be expressed |
| `blaze_actions/tests/artifact_root_test.rs:76` `as_derived_root_null_exec_path_fails` | ArtifactRootTest.asDerivedRoot_nullExecPath_fails (.../lib/actions/ArtifactRootTest.java:101) | Rust has no null; ArtifactRoot.asDerivedRoot(null, ...) cannot be expressed |
| `blaze_actions/tests/artifact_test.rs:126` `test_memory_usage` | ArtifactTest.testMemoryUsage (.../lib/actions/ArtifactTest.java:100) | measures JVM heap usage |
| `blaze_build_config/tests/options_diff_test.rs:80` `biff_null_options_throw` | OptionsDiffTest.biff_nullOptionsThrow (.../lib/analysis/config/OptionsDiffTest.java:69) | not applicable: needs nullable BuildOptions (Rust references cannot be null, so OptionsDiff.diff cannot throw NullPointerException) |
| `blaze_options/tests/assignment_converter_test.rs:42` `immutability` | AssignmentConverterTest.immutability (src/test/java/com/google/devtools/common/options/AssignmentConverterTest.java:72) | needs Java Map.Entry.setValue; Rust tuples are owned values, nothing to port |
| `blaze_options/tests/field_option_definition_test.rs:45` `option_definition_rejects_non_options` | FieldOptionDefinitionTest.optionDefinitionRejectsNonOptions (src/test/java/com/google/devtools/common/options/FieldOptionDefinitionTest.java:69) | needs Java reflection: options! accepts only #[option] fields, so a non-option field is a compile error rather than a NotAnOptionException |
| `blaze_options/tests/options_map_conversion_test.rs:29` `as_map_inheritance` | OptionsMapConversionTest.asMap_Inheritance (src/test/java/com/google/devtools/common/options/OptionsMapConversionTest.java:61) | needs options-class inheritance (options! has no `extends`; subclasses are transcribed flat) |
| `blaze_options/tests/options_parser_test.rs:2305` `visit_options_should_fail_without_predicate` | OptionsParserTest.visitOptionsShouldFailWithoutPredicate (src/test/java/com/google/devtools/common/options/OptionsParserTest.java:2431) | null predicate: not representable in Rust (visit_options takes a non-null closure) |
| `blaze_options/tests/options_parser_test.rs:2310` `visit_options_should_fail_without_visitor` | OptionsParserTest.visitOptionsShouldFailWithoutVisitor (src/test/java/com/google/devtools/common/options/OptionsParserTest.java:2436) | null visitor: not representable in Rust (visit_options takes a non-null closure) |
| `blaze_packages/src/package/call_stack.rs:247` `shares_common_tail` | CallStackTest.sharesCommonTail (.../lib/packages/CallStackTest.java:110) | needs CallStack.Node interning (Java weak interner; nodes are not interned here) |
| `blaze_packages/src/starlark_defs/provider.rs:1467` `schemaful_provider_with_depset_is_immutable` | StarlarkProviderTest.schemafulProviderWithDepset_isImmutable (.../lib/packages/StarlarkProviderTest.java:535) | needs a native-constructed depset of a typed element class (Depset.of(String.class, ...)) |
| `blaze_packages/src/starlark_defs/provider.rs:1471` `schemaful_provider_with_depset_becomes_immutable` | StarlarkProviderTest.schemafulProviderWithDepset_becomesImmutable (.../lib/packages/StarlarkProviderTest.java:559) | needs a native-constructed depset of a typed element class (Depset.of(String.class, ...)) |
| `blaze_packages/src/starlark_defs/provider.rs:1475` `schemaful_provider_optimised_immutable` | StarlarkProviderTest.schemafulProvider_optimisedImmutable (.../lib/packages/StarlarkProviderTest.java:588) | needs StarlarkInfo.unsafeOptimizeMemoryLayout (memory optimisation, not ported) |
| `blaze_packages/src/starlark_defs/tests_ignored.rs:201` `test_label` | StarlarkRuleClassFunctionsTest.testLabel (.../lib/starlark/StarlarkRuleClassFunctionsTest.java:1799) | asserts Java Label.toString() or identity of ev.eval results, which Starlark str(Label) does not show |
| `blaze_packages/src/starlark_defs/tests_ignored.rs:206` `test_label_idempotence` | StarlarkRuleClassFunctionsTest.testLabelIdempotence (.../lib/starlark/StarlarkRuleClassFunctionsTest.java:1806) | asserts Java Label.toString() or identity of ev.eval results, which Starlark str(Label) does not show |
| `blaze_packages/src/starlark_defs/tests_ignored.rs:211` `test_label_same_instance` | StarlarkRuleClassFunctionsTest.testLabelSameInstance (.../lib/starlark/StarlarkRuleClassFunctionsTest.java:1813) | asserts Java Label.toString() or identity of ev.eval results, which Starlark str(Label) does not show |
| `blaze_packages/src/starlark_defs/tests_ignored.rs:246` `test_label_get_relative` | StarlarkRuleClassFunctionsTest.testLabelGetRelative (.../lib/starlark/StarlarkRuleClassFunctionsTest.java:2194) | asserts Java Label.toString() or identity of ev.eval results, which Starlark str(Label) does not show |
| `blaze_packages/src/starlark_defs/tests_ignored.rs:266` `test_struct_mutability_shallow` | StarlarkRuleClassFunctionsTest.testStructMutabilityShallow (.../lib/starlark/StarlarkRuleClassFunctionsTest.java:2437) | tests Java Starlark.isImmutable on hand-built StructImpl values (no .bzl code) |
| `blaze_packages/src/starlark_defs/tests_ignored.rs:271` `test_struct_mutability_deep` | StarlarkRuleClassFunctionsTest.testStructMutabilityDeep (.../lib/starlark/StarlarkRuleClassFunctionsTest.java:2446) | tests Java Starlark.isImmutable on hand-built StructImpl values (no .bzl code) |
| `blaze_remote/tests/bulk_transfer_exception_test.rs:45` `should_provide_generic_message_if_only_null_messages` | BulkTransferExceptionTest.shouldProvideGenericMessageIfOnlyNullMessages (.../lib/remote/common/BulkTransferExceptionTest.java:52) | an io::Error has no null message: crate::common::errors has no `new IOException()` and BulkTransferException::get_message does not filter messages (Java: filter(Objects::nonNull)) |
| `blaze_remote/tests/bulk_transfer_exception_test.rs:56` `should_ignore_null_messages_when_getting_message` | BulkTransferExceptionTest.shouldIgnoreNullMessagesWhenGettingMessage (.../lib/remote/common/BulkTransferExceptionTest.java:59) | an io::Error has no null message: crate::common::errors has no `new IOException()` and BulkTransferException::get_message does not filter messages (Java: filter(Objects::nonNull)) |
| `blaze_remote/tests/connection_pool_test.rs:262` `create_below_max_concurrency_fatal_error_prevents_reuse` | SharedConnectionFactoryTest.create_belowMaxConcurrency_fatalErrorPreventsReuse (.../lib/remote/grpc/SharedConnectionFactoryTest.java:167) | SharedConnectionFactory's fatalErrorPredicate (a Netty NativeIoException drops the connection) is not ported: a tonic channel reconnects by itself |
| `blaze_remote/tests/connection_pool_test.rs:305` `create_interrupt_terminate` | SharedConnectionFactoryTest.create_interrupt_terminate (.../lib/remote/grpc/SharedConnectionFactoryTest.java:305) | Java interrupts the thread blocked in blockingGet(); a Rust waiter is a future and is dropped instead (create_dispose_when_waiting_for_connection_creation_do_not_cancel_creation) |
| `blaze_remote/tests/grpc_cache_client_test.rs:603` `test_virtual_action_input_support` | GrpcCacheClientTest.testVirtualActionInputSupport (.../lib/remote/GrpcCacheClientTest.java:310) | asserts on JVM heap usage (System.gc, Runtime.totalMemory/freeMemory) around a 64 MB upload of a VirtualActionInput, which has no counterpart; the streaming it guards is covered by ByteStreamUploader's and Chunker's tests |
| `blaze_remote/tests/remote_download_idle_timeout_interceptor_test.rs:219` `byte_stream_read_defers_timeout_without_queueing_tasks_for_each_message` | RemoteDownloadIdleTimeoutInterceptorTest.byteStreamRead_defersTimeoutWithoutQueueingTasksForEachMessage (.../lib/remote/RemoteDownloadIdleTimeoutInterceptorTest.java:116) | scheduler internals: Rust's idle timeout has no ScheduledExecutorService, ScheduledFuture or nanoTime supplier to inject, so the task count, the cancelled successor and the scheduled delays (3s, 2s) cannot be observed; the observable part (activity defers the timeout) is byte_stream_read_activity_defers_timeout |
| `blaze_remote/tests/remote_download_idle_timeout_interceptor_test.rs:232` `byte_stream_read_forwards_callbacks_when_reset_timeout_fails` | RemoteDownloadIdleTimeoutInterceptorTest.byteStreamRead_forwardsCallbacksWhenResetTimeoutFails (.../lib/remote/RemoteDownloadIdleTimeoutInterceptorTest.java:168) | scheduler internals: needs a ScheduledExecutorService whose schedule() throws; Rust's idle timeout is tokio::time::timeout and has no scheduler to inject |
| `blaze_remote/tests/remote_spawn_runner_with_grpc_remote_executor_test.rs:1445` `pass_unavailable_error_with_stack_trace_stack_trace` | not found | Java stack traces (verboseFailures appends Throwables.getStackTraceAsString) have no counterpart: asserts the message contains "com.google.devtools.build.lib.remote" |
| `blaze_remote/tests/remote_spawn_runner_with_grpc_remote_executor_test.rs:1449` `pass_internal_error_with_stack_trace_stack_trace` | not found | Java stack traces (verboseFailures appends Throwables.getStackTraceAsString) have no counterpart: asserts the message contains "com.google.devtools.build.lib.remote" |
| `blaze_remote/tests/remote_spawn_runner_with_grpc_remote_executor_test.rs:1453` `pass_cache_miss_error_with_stack_trace_stack_trace` | not found | Java stack traces (verboseFailures appends Throwables.getStackTraceAsString) have no counterpart: asserts the message contains "RemoteSpawnRunnerWithGrpcRemoteExecutorTest.passCacheMissErrorWithStackTrace" |
| `blaze_remote/tests/remote_spawn_runner_with_grpc_remote_executor_test.rs:1457` `pass_repeated_orphaned_cache_miss_error_with_stack_trace_stack_trace` | not found | Java stack traces (verboseFailures appends Throwables.getStackTraceAsString) have no counterpart: asserts the message contains "passRepeatedOrphanedCacheMissErrorWithStackTrace" |
| `blaze_remote/tests/rx_utils_test.rs:145` `to_transfer_result_on_other_error_propagate_error` | RxUtilsTest.toTransferResult_onOtherError_propagateError (.../lib/remote/util/RxUtilsTest.java:114) | no counterpart: every transfer error is an io::Error (an `Exception` that is not an IOException would be a panic) |
| `blaze_remote/tests/rx_utils_test.rs:242` `merge_bulk_transfer_on_other_error_cancel_other_transfers` | RxUtilsTest.mergeBulkTransfer_onOtherError_cancelOtherTransfers (.../lib/remote/util/RxUtilsTest.java:191) | no counterpart: every transfer error is an io::Error (an `Exception` that is not an IOException would be a panic) |
| `blaze_remote/tests/utils_test.rs:68` `test_grpc_aware_error_message_verbose_failures` | UtilsTest.testGrpcAwareErrorMessage_verboseFailures (.../lib/remote/UtilsTest.java:52) | Rust errors carry no stack trace: grpc_aware_error_message appends nothing with verbose_failures (PORT note in utils.rs) |
| `blaze_repo_fetch/tests/http_connector_multiplexer_test.rs:87` `thread_is_interrupted_throws_ie_pronto_and_does_nothing_else` | HttpConnectorMultiplexerTest.threadIsInterrupted_throwsIeProntoAndDoesNothingElse (.../lib/bazel/repository/downloader/HttpConnectorMultiplexerTest.java:102) | Blaze has no thread interruption |
| `blaze_repo_fetch/tests/progress_input_stream_test.rs:93` `available_calls_delegate` | ProgressInputStreamTest.available_callsDelegate (.../lib/bazel/repository/downloader/ProgressInputStreamTest.java:71) | Blaze's InputStream has no available(); nothing to delegate |
| `blaze_repo_fetch/tests/progress_input_stream_test.rs:163` `buffer_reads_after_interval_in_germany_uses_period_as_separator` | ProgressInputStreamTest.bufferReadsAfterIntervalInGermany_usesPeriodAsSeparator (.../lib/bazel/repository/downloader/ProgressInputStreamTest.java:128) | PORT: Blaze formats progress with an English locale only (Java uses Locale.getDefault()) |
| `blaze_repo_fetch/tests/proxy_helper_test.rs:385` `test_non_proxy_hosts_exact_match` | ProxyHelperTest.testNonProxyHostsExactMatch (.../lib/bazel/repository/downloader/ProxyHelperTest.java:390) | needs JVM system property http.nonProxyHosts, which Blaze does not have |
| `blaze_repo_fetch/tests/proxy_helper_test.rs:389` `test_non_proxy_hosts_wildcard_prefix` | ProxyHelperTest.testNonProxyHostsWildcardPrefix (.../lib/bazel/repository/downloader/ProxyHelperTest.java:413) | needs JVM system property http.nonProxyHosts, which Blaze does not have |
| `blaze_repo_fetch/tests/proxy_helper_test.rs:393` `test_non_proxy_hosts_wildcard_suffix` | ProxyHelperTest.testNonProxyHostsWildcardSuffix (.../lib/bazel/repository/downloader/ProxyHelperTest.java:436) | needs JVM system property http.nonProxyHosts, which Blaze does not have |
| `blaze_repo_fetch/tests/retrying_input_stream_test.rs:122` `available_calls_delegate` | RetryingInputStreamTest.available_callsDelegate (.../lib/bazel/repository/downloader/RetryingInputStreamTest.java:63) | Blaze's InputStream has no available(); nothing to delegate |
| `blaze_runtime/src/blaze_command_utils.rs:180` `loader` | ResourceFileLoaderTest.loader (.../lib/util/ResourceFileLoaderTest.java:31) | needs the test resource ResourceFileLoaderTest.message on the class path; Blaze embeds only the server jar's resources |
| `blaze_runtime/src/bugreport.rs:1165` `maybe_set_oom_detector` | BugReportTest.maybeSetOomDetector (.../lib/bugreport/BugReportTest.java:84) | needs an OOM detector: a Rust allocation failure aborts, there is no OOM crash |
| `blaze_runtime/src/bugreport.rs:1219` `nested_throwables` | CrashFailureDetailsTest.nestedThrowables (.../lib/util/CrashFailureDetailsTest.java:45) | a panic has no cause chain or stack trace elements (CrashFailureDetails PORT) |
| `blaze_runtime/src/bugreport.rs:1223` `cause_limit` | CrashFailureDetailsTest.causeLimit (.../lib/util/CrashFailureDetailsTest.java:89) | a panic has no cause chain (CrashFailureDetails PORT) |
| `blaze_runtime/src/bugreport.rs:1227` `cause_cycle` | CrashFailureDetailsTest.causeCycle (.../lib/util/CrashFailureDetailsTest.java:113) | a panic has no cause chain (CrashFailureDetails PORT) |
| `blaze_runtime/src/bugreport.rs:1231` `deep_stack` | CrashFailureDetailsTest.deepStack (.../lib/util/CrashFailureDetailsTest.java:128) | a panic has no stack trace elements (CrashFailureDetails PORT) |
| `blaze_runtime/src/bugreport.rs:1235` `detailed_exit_construction_oom` | CrashFailureDetailsTest.detailedExitConstruction_oom (.../lib/util/CrashFailureDetailsTest.java:143) | needs OutOfMemoryError: a Rust allocation failure aborts |
| `blaze_runtime/src/bugreport.rs:1239` `detailed_exit_construction_wrapped_oom` | CrashFailureDetailsTest.detailedExitConstruction_wrappedOom (.../lib/util/CrashFailureDetailsTest.java:152) | needs OutOfMemoryError: a Rust allocation failure aborts |
| `blaze_runtime/src/bugreport.rs:1243` `detail_exit_construction_crash_with_oom_detector_returns_oom_crash` | CrashFailureDetailsTest.detailExitConstruction_crashWithOomDetector_returnsOomCrash (.../lib/util/CrashFailureDetailsTest.java:185) | needs an OOM detector: a Rust allocation failure aborts |
| `blaze_runtime/src/commands/bep.rs:4157` `oom_first_reported_via_handle_crash` | BazelBuildEventServiceModuleTest.oom_firstReportedViaHandleCrash (.../lib/buildeventservice/BazelBuildEventServiceModuleTest.java:776) | OOM handling (GcThrashingDetector, BugReport.handleCrash) is JVM-only |
| `blaze_runtime/src/commands/bep.rs:4161` `oom_first_thrown_from_skyframe` | BazelBuildEventServiceModuleTest.oom_firstThrownFromSkyframe (.../lib/buildeventservice/BazelBuildEventServiceModuleTest.java:789) | OOM handling (OutOfMemoryError thrown from Skyframe) is JVM-only |
| `blaze_runtime/src/commands/bep.rs:4165` `oom_bes_closes_after_special_case_timeout_thrown_from_skyframe` | BazelBuildEventServiceModuleTest.oom_besClosesAfterSpecialCaseTimeoutThrownFromSkyframe (.../lib/buildeventservice/BazelBuildEventServiceModuleTest.java:861) | OOM handling (OutOfMemoryError thrown from Skyframe) is JVM-only |
| `blaze_runtime/src/dispatcher_tests.rs:437` `test_exec_reports_hard_crash_status` | BlazeCommandDispatcherTest.testExecReportsHardCrashStatus (.../lib/runtime/BlazeCommandDispatcherTest.java:253) | needs OutOfMemoryError: a Rust allocation failure aborts, there is no OOM crash (CrashFailureDetails PORT) |
| `blaze_runtime/src/dispatcher_tests.rs:1669` `exit_forbids_null_exception` | CommandInterruptionTest.exitForbidsNullException (.../lib/runtime/CommandInterruptionTest.java:461) | exit(null): a null exception is not representable (AbruptExitException is taken by value) |
| `blaze_runtime/src/server_log.rs:1834` `get_logger_file_path_on_simple_log_handler_with_file_returns_path` | SimpleLogHandlerTest.getLoggerFilePath_onSimpleLogHandler_withFile_returnsPath (.../lib/util/SimpleLogHandlerTest.java:453) | JVM-only: the LogHandlerQuerier service (Blaze queries its one handler directly) |
| `blaze_runtime/src/server_log.rs:1838` `get_logger_file_path_on_simple_log_handler_without_file_returns_empty` | SimpleLogHandlerTest.getLoggerFilePath_onSimpleLogHandler_withoutFile_returnsEmpty (.../lib/util/SimpleLogHandlerTest.java:471) | JVM-only: the LogHandlerQuerier service (Blaze queries its one handler directly) |
| `blaze_runtime/src/server_log.rs:1842` `get_logger_file_path_on_unsupported_log_handler_fails` | FileHandlerQuerierTest.getLoggerFilePath_onUnsupportedLogHandler_fails (ambiguous: 2 classes) | JVM-only: the LogHandlerQuerier service (Blaze queries its one handler directly) |
| `blaze_runtime/src/server_log.rs:1846` `get_logger_file_path_on_missing_log_handler_fails` | FileHandlerQuerierTest.getLoggerFilePath_onMissingLogHandler_fails (ambiguous: 2 classes) | JVM-only: the LogHandlerQuerier service (Blaze queries its one handler directly) |
| `blaze_runtime/src/server_log.rs:1850` `publish_handles_interrupt` | SimpleLogHandlerTest.publish_handlesInterrupt (.../lib/util/SimpleLogHandlerTest.java:502) | JVM-only: Thread.interrupted() around the handler's I/O |
| `blaze_runtime/tests/profiler_test.rs:909` `test_virtual_thread` | ProfilerTest.testVirtualThread (.../lib/profiler/ProfilerTest.java:1212) | needs virtual threads (Rust has none; Profiler.borrowLane is always null) |
| `blaze_runtime/tests/profiler_test.rs:914` `test_virtual_thread_task_started_after_stop` | ProfilerTest.testVirtualThreadTaskStartedAfterStop (.../lib/profiler/ProfilerTest.java:1286) | needs virtual threads (Rust has none; Profiler.borrowLane is always null) |
| `blaze_runtime/tests/profiler_test.rs:919` `test_virtual_thread_task_ended_after_stop` | ProfilerTest.testVirtualThreadTaskEndedAfterStop (.../lib/profiler/ProfilerTest.java:1313) | needs virtual threads (Rust has none; Profiler.borrowLane is always null) |
| `blaze_shell/tests/command_test.rs:44` `test_illegal_args` | CommandTest.testIllegalArgs (.../lib/shell/CommandTest.java:58) | null arguments are unrepresentable in Rust; the empty-command-line check is covered by test_empty_command_line |
| `blaze_sky_exec/src/skyframe_action_executor.rs:6854` `stress` | ActionInputMapTest.stress (.../lib/actions/ActionInputMapTest.java:391) | randomized stress test of the open-addressed table, which the port replaces by a HashMap |
| `blaze_sky_top/src/cycles_reporter.rs:768` `null_event_handler_test` | CyclesReporterTest.nullEventHandler (.../skyframe/CyclesReporterTest.java:39) | Rust has no null event handler: the parameter is a reference |
| `blaze_sky_top/src/tests/starlark_rule_context_test.rs:3245` `test_create_starlark_action_arguments_with_resource_set_dict_interned` | StarlarkRuleContextTest.testCreateStarlarkActionArgumentsWithResourceSet_dictInterned (.../lib/starlark/StarlarkRuleContextTest.java:1002) | Blaze's SpawnAction keeps a plain ResourceSet, not Java's interned compact ResourceSetOrBuilder (identity of the representation) |
| `blaze_skyframe/src/tests/grouped_deps_test.rs:221` `test_hash_code_not_supported` | ErrorTransienceValueTest.testHashCodeNotSupported (.../skyframe/ErrorTransienceValueTest.java:28) | ErrorTransienceValue.hashCode throws in Java; Rust values have no hashCode to call |
| `blaze_skyframe/src/tests/grouped_deps_test.rs:239` `test_isnt_equal_to_self` | ErrorTransienceValueTest.testIsntEqualToSelf (.../skyframe/ErrorTransienceValueTest.java:39) | ErrorTransienceValue.equals is never called here: values have no equality (no change pruning) **(working tree: ignore gone)** |
| `blaze_skyframe/src/tests/in_memory_graph_test.rs:7` `create_if_absent_batch_sky_key_with_sky_key_interner` | InMemoryGraphTest.createIfAbsentBatch_skyKeyWithSkyKeyInterner (.../skyframe/InMemoryGraphTest.java:99) | SkyKey interning (SkyKeyInterner, usePooledInterning) is not ported |
| `blaze_skyframe/src/tests/in_memory_graph_test.rs:14` `cleanup_pool_weak_interner_reintern` | InMemoryGraphTest.cleanupPool_weakInternerReintern (.../skyframe/InMemoryGraphTest.java:122) | SkyKey interning (SkyKeyInterner, usePooledInterning) is not ported |
| `blaze_skyframe/src/tests/in_memory_graph_test.rs:21` `remove_package_node_not_present_in_graph` | InMemoryGraphTest.removePackageNode_notPresentInGraph (.../skyframe/InMemoryGraphTest.java:138) | label interning of removed package nodes (weakInternPackageTargetsLabels) is not ported **(working tree: ignore gone)** |
| `blaze_skyframe/src/tests/in_memory_graph_test.rs:28` `remove_package_node_no_value_weak_intern_labels_no_crash` | InMemoryGraphTest.removePackageNode_noValueWeakInternLabelsNoCrash (.../skyframe/InMemoryGraphTest.java:146) | label interning of removed package nodes (weakInternPackageTargetsLabels) is not ported **(working tree: ignore gone)** |
| `blaze_skyframe/src/tests/not_ported.rs:49` `validate_exception_type_in_different_position` | ParallelEvaluatorTest.validateExceptionTypeInDifferentPosition (.../skyframe/ParallelEvaluatorTest.java:2488) | SkyFunctionException.validateExceptionType checks the Java exception classes given to getValueOrThrow (a supertype of RuntimeException is an IllegalStateException); get_value_or_throw takes one concrete Rust error type, there is no class to check |
| `blaze_skyframe/src/tests/not_ported.rs:58` `validate_exception_type_with_different_exception` | ParallelEvaluatorTest.validateExceptionTypeWithDifferentException (.../skyframe/ParallelEvaluatorTest.java:2527) | SkyFunctionException.validateExceptionType checks the Java exception classes given to getValueOrThrow (Exception, NullPointerException, InterruptedException); get_value_or_throw takes one concrete Rust error type, there is no class to check |
| `blaze_skyframe/src/tests/not_ported.rs:174` `inject_graph_transformer_transformed_graph_used_for_in_memory_graph` | MemoizingEvaluatorTest.injectGraphTransformer_transformedGraphUsedForInMemoryGraph (.../skyframe/MemoizingEvaluatorTest.java:186) | the graph is the concrete InMemoryGraphImpl; injectGraphTransformerForTesting is ported as a listener hook on it (graph_listener.rs), so getInMemoryGraph cannot return a substituted (mock) graph |
| `blaze_vfs/tests/unix_path_test.rs:65` `test_normal_strings_do_not_allocate` | PathAbstractTest.testNormalStringsDoNotAllocate (.../lib/vfs/PathAbstractTest.java:54) | Java String identity (isSameInstanceAs on the input string) has no Rust analogue; PathFragment always stores its own Arc<str> |

### `NA-JDK-CGROUP` (5): proposal: not applicable, a test of HotSpot's CgroupController (test_cgroupSubsystem_linux.cpp), not of Bazel; no caller

| Rust test | Java test (path:line) | Why (stated reason) |
| --- | --- | --- |
| `blaze_optdefs/src/common/container_tests.rs:688` `read_numerical_key_value_failure_cases` | not found | CgroupController::read_numerical_key_value is not ported (no caller in Blaze) |
| `blaze_optdefs/src/common/container_tests.rs:695` `read_numerical_key_value_success_cases` | not found | CgroupController::read_numerical_key_value is not ported (no caller in Blaze) |
| `blaze_optdefs/src/common/container_tests.rs:738` `read_numerical_key_value_null` | not found | CgroupController::read_numerical_key_value is not ported (no caller in Blaze) |
| `blaze_optdefs/src/common/container_tests.rs:852` `read_numerical_key_beyond_max_path` | not found | CgroupController::read_numerical_key_value is not ported (no caller in Blaze) |
| `blaze_optdefs/src/common/container_tests.rs:859` `read_numerical_key_file_not_exist` | not found | CgroupController::read_numerical_key_value is not ported (no caller in Blaze) |

### `NA-GOOGLE` (1): proposal: not applicable, Google-internal logging service

| Rust test | Java test (path:line) | Why (stated reason) |
| --- | --- | --- |
| `blaze_runtime/src/bugreport.rs:1169` `log_exception` | BugReportTest.logException (.../lib/bugreport/BugReportTest.java:191) | logging only: logException reports to a remote logging service in released Google builds |

### `UNSURE` (4; not proposals, listed here for want of a section)

| Rust test | Stated reason | The check that decides it |
| --- | --- | --- |
| `blaze_bzlmod_model/tests/index_registry_test.rs:152` `test_http_url_with_netrc_creds` | needs the HTTP downloader and netrc credentials (DownloadManager) | DownloadManager is ported in blaze_repo_fetch (above blaze_bzlmod_model); check whether IndexRegistryTest.testHttpUrlWithNetrcCreds can run from blaze_bzlmod or blaze_repo_fetch |
| `blaze_optdefs/src/common/options_utils.rs:257` `multiple_paths` | needs StandardSystemProperty.USER_HOME (the JVM's user.home) | check OptionsUtils.PathFragmentConverter at the pin: if Blaze expands ~ from $HOME the test is portable with HOME set (then REASON-FALSE), else NOT-APPLICABLE |
| `blaze_optdefs/src/common/options_utils.rs:273` `single_path` | needs StandardSystemProperty.USER_HOME (the JVM's user.home) | check OptionsUtils.PathFragmentConverter at the pin: if Blaze expands ~ from $HOME the test is portable with HOME set (then REASON-FALSE), else NOT-APPLICABLE |
| `blaze_rules/src/config/config_setting.rs:959` `to_option_label_is_in_command_line_option_package` | expected value is not from Java or the oracle: Java's createInMainRepo("//command_line_option") makes an absolute package fragment, so the label prints as ///command_line_option:cpu; needs an oracle recording | record the label the oracle prints for //command_line_option:cpu; then the test runs |

## 5. Tests deleted instead of ignored (a sample)

**Sample.** `deleted.py` took every Rust test file whose header says "Port of `...Test.java`"
and whose Java class name is unique under `src/test/java`: 368 test classes in 32 crates,
6,164 Java `@Test` methods. A method counts as present if any test function in the workspace
has its snake_case name (or that name plus a suffix), or `Class.method` is written anywhere in
a `.rs` file. That is generous to the port, and blind to classes ported without such a header,
to inner test classes and to tests ported under another name. It is a sample, not a census.

**Result.** 362 classes have every method accounted for. Six classes lack 114 methods, with
no `#[ignore]` placeholder and no `not_ported.rs` row. I confirmed each class by searching the
tree for several of the names in both spellings.

| Port | Java class | Java tests | No trace | What the port says |
| --- | --- | ---: | ---: | --- |
| `blaze_sky_top/src/tests/build_view_test.rs` | `analysis/BuildViewTest.java` | 58 | 35 | nothing; the header calls the file the port of the class. First missing: `testGetDirectPrerequisites:539`, `testOutputFilterSeeWarning:559`, `testOutputFilter:566`, `testOutputFilterWithDebug:576`, `testAnalysisEntryHasActionsEvenWithError:722`, `testHelpfulErrorForWrongPackageLabels:737`, `testNewActionsAreDifferentAndDontConflict:757`, `testMultiBuildInvalidationRevalidation:798` |
| `blaze_runtime/tests/sequenced_skyframe_executor_test.rs` | `skyframe/SequencedSkyframeExecutorTest.java` | 33 | 30 | a doc comment (lines 15-22) lists them as "Not ported yet"; a comment is not a placeholder and is in no count |
| `blaze_exec/tests/file_artifact_value_test.rs` | `skyframe/FileArtifactValueTest.java` | 27 | 20 | header: "the other tests need the file-system fixtures ... and are not ported here" (`testCtimeInEquality:160` to `addToFingerprint_fileWithDigestNotEqualToFileWithOnlyMtime:526`) |
| `blaze_sky_loading/src/tests/filesystem_value_checker_test.rs` with `blaze_sky_exec` `output_checker` | `skyframe/FilesystemValueCheckerTest.java` | 39 | 17 | header sends the action-output tests to blaze_sky_exec; 16 are there, these 17 are in neither (`getDirtyActionValues_*ArchivedFile*` 343-452, `testRemoteAndLocalArtifacts:1392` to `testRemoteTreeArtifacts_archivedRepresentationExpired:1864`, `testPropagatesRuntimeExceptions:1910`) |
| `blaze_exec/tests/skyframe_tree_artifact_value_test.rs` | `skyframe/TreeArtifactValueTest.java` | 34 | 11 | header: "the `TreeArtifactValue.Builder` part"; missing `createsCorrectEmptyValueWithArchivedRepresentation:158`, `cannotCreateBuilderForNonTreeArtifact:178`, `cannotMixParentsWithinSingleBuilder:191`, `cannotAddArchivedRepresentationWithWrongParent:204`, four `nullDigests*` 239-296, three `findChildEntryByExecPath_*` 319-348 (the product function is ported: `blaze_sky_exec/src/skyframe_action_executor.rs:5033`) |
| `blaze_starlark/tests/depset_test.rs` | `collect/nestedset/DepsetTest.java` | 34 | 1 | `testElementTypeOf:367` |

Full lists: `~/.cache/blaze/work/ignore-audit/deleted2.tsv` (last column). One false alarm of
the script is left out: `UiEventHandlerTest`'s `handleOutputEvent_*` cases run in
`blaze_events/src/ui.rs:1607` through a macro.

Related, and counted in the table rather than here: `blaze_sky_top/src/tests/starlark_rule_implementation_functions_test.rs`
keeps 129 placeholders named "not ported: `<Java method>`", which is the honest form of the
same thing.

## 6. Findings

### S1

None shown. Nothing was run.

### S2

**S2-1. A false reason that blames the Java test.**
`crates/blaze_sky_top/src/tests/flag_set_function_test.rs:932`
`clear_user_documentation_of_valid_configs`: "fails at the pin: the expected text lacks the
blank lines FlagSetFunction.supportedConfigsDesc writes ...". The Java test at the pin has the
blank lines: `FlagSetFunctionTest.java:1450-1458` is a text block whose lines 1452 and 1456 are
empty, and it agrees with `FlagSetFunction.java:689` (`"\nThis project supports:\n"`) and `:704`
(`"\nThis policy is defined in %s.\n"`). The Rust expectation (`flag_set_function_test.rs:957-961`)
dropped the two empty lines when the block was transcribed. The expectation is not Java's
(PORTING.md: "Expected values come from the Java test or from the oracle"), and the ignore
hides a test that, by the reason's own account of Blaze's output, would pass with Java's text.
Fix the string, remove the ignore, run it.

**S2-2. Seventeen ignores hide a behaviour the reason says differs from Java** (unblocker
`KNOWN-DIFF` in the table). Each is product code doing something else than Java, kept out of
sight by the ignore; none has a row in `docs/not-ported.md` or, as far as the reason says, a
ruling. Some are declared in a `PORT:` note; a note is not a ruling.

| Row | Java test | The difference, in the reason's words |
| --- | --- | --- |
| `blaze_exec/tests/test_xml_output_parser_round3_test.rs:5132` | an oracle case of the file | "Java accepts, Blaze rejects" a test.xml whose token spans Xerces' buffer end (`eager_chunk_start`). **S1 candidate**: valid input, different result; what a rejected test.xml does to the test's reported result I could not see without a run |
| `blaze_sky_loading/src/tests/starlark_rule_class_functions_test.rs:275` | `StarlarkRuleClassFunctionsTest.testRuleClassTooLongAttributeName:789` | "a rule export error aborts the assignment instead of being reported as an event at the rule() location"; the reason calls it "review S4", it is a behaviour difference (which statements after the bad rule run, and where the error is reported) |
| `blaze_runtime/tests/metrics_collector_build_test.rs:388` | `MetricsCollectorTest.buildGraphAndArtifactMetrics:230` | "after the null build of //a the graph has 575 nodes where Java expects ... 612": the kept graph has 37 nodes fewer than Java's test expects |
| `blaze_sky_loading/src/tests/package_function_test.rs:905` | `PackageFunctionTest.testPackageRecordsLoadedModules:1774` | `Package.Declarations` stores the transitive loads only; Java stores the direct loads |
| `blaze_build_config/tests/build_configuration_value_test.rs:304` | `BuildConfigurationValueTest.testConfigFragmentsAreShareableAcrossConfigurations:208` | "the Rust FragmentFactory does not cache fragments" |
| `blaze_bzlmod_model/tests/attribute_values_adapter_test.rs:73` | `AttributeValuesAdapterTest.testTuple:95` | "Tuple is normalized to a list by the Starlark bridge, AttributeValue has no tuple kind" (the lockfile's attribute values) |
| `blaze_skyframe/src/tests/eager_invalidator_test.rs:500-510` (six, macro) | `EagerInvalidatorTest.interruptChild:349`, `interruptRecoversNextTime:502`, `interruptThreadInReceiver:538` | "invalidation is not interruptible here (invalidation.rs)" |
| `blaze_skyframe/src/tests/memoizing_evaluator_test.rs:4462` | `MemoizingEvaluatorTest.dirtyAndChangedValueIsChanged:3478` | invalidation is sequential (declared in lib.rs `Not ported`) |
| `blaze_remote/tests/grpc_remote_executor_test.rs:743` | `GrpcRemoteExecutorTest.executeRemotely_holdsChannelLeaseUntilExecuteStreamCompletes:519` | "needs a connection pool: the port's ReferenceCountedChannel multiplexes one HTTP/2 connection (no maxConcurrency, no channel creations to count)" |
| `blaze_remote/tests/remote_module_test.rs:916` | `RemoteModuleTest.executorService_withoutBuildRequestOptions_preservesPoolSize:834` | "the remote calls run on the shared runtime, which --jobs does not size" |
| `blaze_exec/tests/dynamic_spawn_strategy_test.rs:650` | `DynamicSpawnStrategyTest.noDeadlockWithSingleThreadedExecutor:748` | no executor service in the dynamic strategy (declared PORT) |
| `blaze_exec/tests/sandbox_abstract_containerizing_sandboxed_spawn_test.rs:197` | `AbstractContainerizingSandboxedSpawnTest.testMoveOutputs_warnOnceIfCopyHappened:140` | "logging is dropped in the port": a `java.log` warning, the kind the skip audit of 12-03 ruled unported code |

For each: port the behaviour, or put the row to root for a ruling and record it; the reason
then cites the ruling. The last four are the weakest (internals with little a user can see);
the first six are observable.

**S2-3. 114 Java tests without a placeholder** (section 5). PORTING.md: "A test needing missing
infrastructure is `#[ignore = "needs <what>"]`, never deleted." They are in no count
(`#[ignore]`, `unported!`, the Java map), so the measure "unported code" misses them. Add the
placeholders with reasons (`BuildViewTest` 35, `SequencedSkyframeExecutorTest` 30,
`FileArtifactValueTest` 20, `FilesystemValueCheckerTest` 17, `TreeArtifactValueTest` 11,
`DepsetTest` 1), or port them.

### S3 (honest: the port is missing and the row says so)

- **S3-1.** `HARNESS` 462, `PRODUCT` 86 (103 less the 17 of S2-2), `RESTART-MODEL` 106: section 2.
- **S3-2.** Five `PRODUCT` rows are text differences of starlark-rust or the regex crate
  (`KNOWN-TEXT`): "text, for the end" by the ruling of 12-03. They should be in the owners'
  STATE.md lists under that heading; I did not check that they are.
- **S3-3.** Twenty `PRODUCT` rows claim the Java is dead at the pin. Verified for
  `TreeArtifactValue.MultiBuilder` (7 rows; no reference in `src/main/java` outside
  `TreeArtifactValue.java`) and fileset output kind (4 rows; `RuleClass.Builder.setOutputFileKind`,
  `RuleClass.java:1517`, has no caller). Likely for generated traversal roots (9 rows; the only
  `isRootGenerated` in `src/main/java` is `ArtifactFunction.java:598`, which returns false, as the Rust port at
  `recursive_filesystem_traversal_function.rs:160` does). Root rules under the dead-method rule
  of the brief; none is ruled yet.
- **S3-4.** `P-PKGLOADER` (18 rows): `AbstractPackageLoader` is a library for tools outside the
  Bazel binary. Root may rule it out; until then it is unported code.

### S4

- **S4-1. 396 `STALE` reasons** (section 3a). The work they stand for is honest (the tests are
  not written, or not run), the reasons mislead planning: 113 say analysis is missing, 33 say
  runfiles are, 32 say incremental evaluation is. Correct each when its test is touched. The
  ten `S-GAP` tests have bodies and name `unported!` sites that are gone; they may simply pass.
- **S4-2. 272 `UNWRITTEN` reasons** name no blocker (section 3b), against PORTING.md's form.
- **S4-3. 69 `DUP` placeholders** inflate the count; 30 are the two halves of
  `ModuleFileFunctionTest` in blaze_bzlmod ignoring each other's cases.
- **S4-4. The measure.** `grep '#\[ignore'` counts 141 too few (macros) and 10 too many
  (comments, DESIGN.md) at this commit. `python3 extract.py` plus the macro expansion in
  `classify.py` gives the test count; root may want it under `scripts/`.
- **S4-5.** `blaze_shell/tests/interruptible_test.rs` (one row, `SLOW`): "takes 20 seconds" is
  not a reason; Java runs it.
- **S4-6.** Six reasons name the wrong place for the running test
  (`blaze_analysis/src/platform/platform_utils.rs:80-105` say blaze_exec; the tests run in
  `blaze_remote/tests/platform_utils_test.rs:78-148`).
- **S4-7.** Of my `NOT-APPLICABLE` proposals, three are already answered by the owners: the
  working tree runs `blaze_skyframe/src/tests/grouped_deps_test.rs:239` and
  `in_memory_graph_test.rs:21` and `:28` (I proposed them as JVM equality and interning;
  section 4 marks them). Root should prefer the owner's port to my proposal wherever a row
  says "working tree: ignore gone". Two other ignores are gone there too
  (`blaze_runtime/src/bugreport.rs:1177` `halt`, `blaze_sky_top/src/tests/execution_transition_factory_test.rs:37`).

### Not a finding, for root

`df -h /home` showed 112 GB free at 07:40 (AGENTS.md: below 150 GB, `scripts/clean-target`).
I created 66 MB under `~/.cache/blaze/work/ignore-audit/tree` and deleted it.

## 7. Verdict

**STOP, bound to `2e043e0`.** Blocking: S2-1 (false reason over a mistranscribed Java
expectation), S2-2 (seventeen ignores over stated behaviour differences without a ruling; one an
S1 candidate), S2-3 (114 Java tests of ported classes with no placeholder). Each is cleared by
the fix named with it, or by Java evidence that the finding is wrong, and a re-check by this
role.

What root asked for is in sections 1 to 4 and does not wait on the STOP: of 1,515 ignored
tests, 635 need nothing built (69 duplicates, 292 stale reasons over existing things, 274
unwritten or wrongly reasoned), 202 wait on one test rule class provider, 106 on the restart
model, 170 are proposals for root's ruling, and the other 402 wait on the smaller harness
pieces and product ports of section 2.
