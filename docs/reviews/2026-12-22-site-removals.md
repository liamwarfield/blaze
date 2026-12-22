# Review: the site removals outside `blaze_skyframe`, 57l to 57n

**Verdict: PASS**, bound to commit `62fa38c2` (checkpoint 57n).

Range read: `git diff 21b28879..62fa38c2 -- crates ':!crates/blaze_skyframe'` (267 files, 8,743
added lines). Reviewer: Fable 5.2, read-only. **I ran nothing**: no Cargo, no build, no probe, no
oracle. Every statement below comes from reading the Rust at `62fa38c2` (`git show`, `git diff`),
the Java at the pin (`~/.cache/blaze/src/bazel-9.3.2`) and `docs/not-ported.md` at `62fa38c2`.
Report written 2026-12-22 16:22 (from `date`).

No S1 was found. Three S2 findings are listed; none of them is a wrong result on a product path
today, so I do not block on them, but F-1 and F-2 are untrue statements of record and should be
corrected at the next landing of their owners.

## Counts

| Rank | Count | Ids |
|---|---|---|
| S1 | 0 | |
| S2 | 3 | F-1, F-2, F-3 |
| S3 | 4 | F-4, F-5, F-6, F-7 |
| S4 | 4 | F-8 to F-11 |
| Text, order or format only (not blocking, decision 2026-12-22 12:10) | 4 | T-1 to T-4 |

## The 26 sites

Lines are at `62fa38c2`; "~" marks a line taken from the hunk header, not counted exactly.

| # | Site (file:line) | What replaced it | Java | Result |
|---|---|---|---|---|
| 1 | `blaze_build_config/src/starlark_transition.rs:181` | class A `unreachable!`: a range without its Starlark object | `net/starlark/java/eval/RangeList.java:54` | right. `to_java_object` (no owner) has no caller outside `mod tests` of that file (line 2098 on); a `should_panic` test pins the arm |
| 2 | `blaze_config/src/transitions.rs:~703` (`provide`), fallback at `:~497` | port: `RangeList.hashCode`, a nested transition's own hash, identity hash for every other class | `RangeList.java:128`; `StarlarkDefinedConfigTransition.java:330`, `:399` | range port right (constant 234982346, start, `Objects.hash(start, size, step)`). Fallback: T-2 |
| 3 | `blaze_exec/src/actions/action_template.rs:169` | class A `unreachable!`: no key factory | `skyframe/ActionTemplateExpansionValue.java:53` | right. Installed in `blaze_sky_top/src/skyframe_executor.rs:664` and `blaze_sky_exec/src/lib.rs:86`; the only product caller is `SpawnActionTemplate` (`blaze_analysis/src/actions/spawn_action_template.rs:179`), which runs in analysis |
| 4 | `blaze_packages/src/attribute/attribute.rs:77` (arms `:87`, `:94`) | repr fallback through `java_object_to_string`; two class A `unreachable!` | `packages/Attribute.java:218` AllowedValueSet; JDK `Object.java:268` | class A right (`starlark_data_of`, `attr_module.rs:610` on, gives a form other than `Other` only for None, bool, string, int, float, Label, list, tuple, dict, and `java_to_string_of_value` answers for each). Fallback: T-1 |
| 5 | `blaze_packages/src/rule_class/advertised_provider_set.rs:137` | class A `unreachable!`; `LateBoundAliasProvider` added to the table; a test over every rule class | `packages/AdvertisedProviderSet.java:91`; `rules/LateBoundAlias.java:124`; `rules/platform/ToolchainRule.java:47` | right. The pin has exactly these two `advertiseProvider(<Class>)` calls in `src/main/java` (the third hit, `StarlarkDefinedAspect.java:250`, passes Starlark identifiers) |
| 6 | `blaze_protos/build.rs:~690` | error returned: `InvalidProtocolBufferException` with a text of Blaze's own after `java.lang.NullPointerException: ` | protobuf `JsonFormat.java:1634` mergeWrapper | behaviour right (the parse fails as Java's does). Text: T-3 |
| 7 | `blaze_query_testing/src/lib.rs:~357` | port: `set_syscall_cache` for the loading kinds too; harness serves the delegating cache in loading-only mode | test `SkyframeQueryHelper.java:378` | right (Java: `delegatingSyscallCache.setDelegate`) |
| 8 | `blaze_repo_fetch/src/downloader/jdk_http_auth.rs:~549` | port: MD2, SHA3-224/256/384/512, SHAKE128-256, SHAKE256-512 | JDK `SunEntries.java:240`, `:259`, `:267` (line cites only) | right as far as read; modules `md2.rs` and `sha3.rs` not read line by line (see "Not read") |
| 9 | same file `:~886` | NFC through `unicode-normalization` | JDK `DigestAuthentication.java:707` | F-7 (declared deviation, Unicode 18 against 16, with a row) |
| 10, 11 | same file `:~1684` to `:~1735` (two sites: not UTF-8, not ASCII) | port: `new_string_utf` (modified UTF-8 as recorded), lookup in ISO-8859-1, "localhost" on failure | JDK `InetAddress.java:1780`, `NTLMAuthentication.java:136` | right against the cited lines; the decoder has no Java source and follows the recordings named in its comment, with the unrecorded cases named. Recordings not read |
| 12 | `blaze_repo_rules/src/debug_print.rs:~234` | `java_object_to_string` | `StarlarkFunction.toString`, `BuiltinFunction.java:206` | T-1 |
| 13 | `blaze_repo_rules/src/starlark/repository_module.rs:~507` | `java_object_to_string` | `bazel/bzlmod/ModuleExtension.java:37` | T-1 |
| 14 | `blaze_repo_rules/src/starlark/wasm.rs:~326`, `:~383` (SIMD) | error returned before instantiation when the module's code has any SIMD instruction; v128 arguments and results ported as two slots | Chicory 1.5.2 (no source at the pin) | F-4; text T-4 |
| 15 | same file `:784` (funcref parameter) | error returned: `funcref values are not supported by Blaze's WebAssembly engine` | Chicory `InterpreterMachine.java:86` | F-5 (honest, row true as far as it can be read) |
| 16 | same file `:828` (funcref result) | same error | Chicory `InterpreterMachine.java:134` | F-5 |
| 17 | `blaze_sky_top/src/build_tool.rs:1173` | class A `unreachable!`: no aquery dump hook | `buildtool/BuildTool.java:570` | right. The two product constructions (`blaze_runtime/src/commands/build.rs:993`, `blaze_cquery/src/commands/mod.rs:126`) both call `with_aquery_dump_after_build` |
| 18 | `blaze_sky_top/src/testing/build_view_test_case.rs:~590` | class B: a reset hands the graph to the stored result (`DetachedGraph`); `unreachable!` if neither kept nor handed over | test `AnalysisTestCase.java:157` | right, harness only |
| 19 | same file `:~1713` | port: another path entry is invalidated at the call on the kept graph | `skyframe/SkyframeExecutor.java:4477` | right, harness only |
| 20 | same file, `check_no_starlark_flags` removed (`:~2024`, `:~2130`) | port: Starlark flags are parsed by `create_build_options_for_testing` | test `AnalysisTestCase.java:311`, `BuildViewTestCase.java:463` | right, harness only |
| 21 | same file `:~3247` | port: `generating_action_crash` panics with Java's wrapped message | `SkyframeExecutor.java:2743`; `AbstractParallelEvaluator.java:458` | right, harness only (a panic that stands for Java's exception) |
| 22 | `blaze_sky_top/src/testing/java/java_info.rs:366` | `native_info_creation_location` | `packages/NativeInfo.java:53`, `Info.java:61` | F-3 |
| 23 | `blaze_sky_top/src/testing/test_rule_class_provider.rs:~104` | port: `add_minimal_rules`, `MinimalPrerequisiteValidator` | test `TestRuleClassProvider.java:111`, `:122` | right for rules, fragments and validator; F-6 for the Starlark toplevels |
| 24 | `blaze_sky_top/src/tests/starlark_attr_transition_provider_test.rs:306` | class B replaced by the port of `setupNdk` | test `BazelMockAndroidSupport.java:29` | right; two tests un-ignored with their bodies unchanged |
| 25 | same file `:~3216` | port: `get_attribute_mapper_for_testing`, and the Java lines after it | `skyframe/ConfiguredTargetAndData.java:335` | right (compared with Java lines 2941 to 2954) |
| 26 | `blaze_sky_top/src/tests/starlark_defined_aspects_test_3.rs:~4244` | class C: the stand-in helper removed; the test keeps its ignore | `StarlarkDefinedAspectsTest.java:10294` | right: `#[ignore]` at `:4206` names serialization (root, 2026-12-04) |

No site in the range was replaced by a quiet default on a product path. The nearest cases are
T-1 and T-2 (a text that Java itself makes from an identity hash or a class name) and F-3 (harness).

## Findings

### F-1 (S2) The `java.util.Scanner` row states a fact that is false at the pin

- Row: `docs/not-ported.md:72` at `62fa38c2` (`| 2026-12-22 | java.util.Scanner with a regex
  delimiter ...`). It says "No Bazel code reaches it" and that Bazel's only `Scanner` uses are
  `UnifiedController.java:41` and `UnifiedCpu.java:44`, `:54`, "with no delimiter set".
- Java: `lib/util/io/MessageInputStreamWrapper.java:64` declares
  `DELIMITER = Pattern.compile("(?<=\\n\\})(?=\\{\\n)")` and `:70` is
  `new Scanner(checkNotNull(stream), UTF_8).useDelimiter(DELIMITER)`: a Scanner with a regex
  delimiter, in product code. A fifth use, `sandbox/cgroups/VirtualCgroup.java:171`, is also
  missing from the row.
- Rust: the row's consequence is in the range, `crates/blaze_util/src/java_regex/engine/regex_test_10.rs`
  (the stub `grapheme_scanner` removed with a comment naming the row). Blaze ports the JSON
  wrapper inline (`crates/blaze_exec/src/exec/io/message_input_stream_wrapper.rs:160`).
- Effect: a not-applicable test is counted on a reason that is not true. The ruling may well
  stand on another reason (the JDK test's delimiter is `\b{g}`, which no Bazel code uses; the one
  regex delimiter Bazel uses is ported as a fixed split), but that is not what the row says.
- Masked by: nothing fails; the row is only read.
- Expected: the row corrected to name all five uses and the true reason, and root rules again on
  the corrected fact (the same repair as the `registerDependencies` row).
- Shown wrong by: evidence that `MessageInputStreamWrapper.java:70` is not at the pin.

### F-2 (S2) Four added ignore reasons are untrue

- Rust: `crates/blaze_packages/src/attribute/tests_mappers.rs:151`, `:155`, `:159`, `:163`
  (`test_visitation_with_default_values`, `test_get_reachable_labels_with_default_values`,
  `test_computed_default_with_configurable_deps`, `test_computed_default_without_configurable_deps`).
  The reason says blaze_sky_top's `BuildViewTestCase` "has no such hook" for a test-only native
  rule class.
- Java: test `analysis/select/AggregatingAttributeMapperTest.java:87` overrides
  `createRuleClassProvider` with two `addRuleDefinition` calls and `addStandardRules`.
- The hook exists: `BuildViewTestCase::use_rule_class_provider`
  (`crates/blaze_sky_top/src/testing/build_view_test_case.rs:1733`, present at `21b28879` too)
  with `ConfiguredRuleClassProviderBuilder::add_rule_definition`; the same Java override is
  already ported that way in
  `crates/blaze_sky_top/src/tests/attribute_mapper_and_native_existing_rules_cc_test.rs:387-409`.
- Effect: four tests stay ignored under class "needs a harness" when what they need is two rule
  definitions (`RULE_WITH_DEFAULT`, `RULE_WITH_COMPUTED_DEFAULT`) written in a test. Their
  bodies are empty.
- Expected: the four tests ported, or the reason changed to what is missing.
- Shown wrong by: a reason why `use_rule_class_provider` cannot carry these two rule classes.

### F-3 (S2, harness only) A loud failure became an unchecked default

- Rust: `crates/blaze_sky_top/src/testing/java/java_info.rs:366` and
  `native_info_creation_location` (end of the file). At 57l the arm was `unported!` with the
  comment "Stays unported (not unreachable): no Java line excludes it".
- Java: `packages/NativeInfo.java:53`. Three native infos pass a location to the super
  constructor at the pin: `DefaultInfo`, `TemplateVariableInfo` and `PlatformInfo`. The Rust
  answers for the first two and gives `Location.BUILTIN` for `PlatformInfo` (its own PORT note
  says Blaze's `PlatformInfo` keeps no location).
- Effect: none today. The arm is not reached, because the extracts before it fail for every
  native info; the function is in `src/testing`.
- Masked by: the arm being unreached.
- Expected: `unreachable!` with that argument, or the `PlatformInfo` location ported; not a
  value that would be wrong if reached.
- Shown wrong by: a `PlatformInfo` at the pin whose creation location is always `BUILTIN`.

### F-4 (S3) SIMD: a call fails that Bazel runs

- Rust: `crates/blaze_repo_rules/src/starlark/wasm.rs` `first_simd_instruction`,
  `simd_unsupported`, and the check at the top of `run` (`:~576`).
- Effect: a module with a SIMD instruction anywhere in its code fails every `execute_wasm`
  call, also when the call would not execute that instruction; Bazel (Chicory) runs such a call.
  A module built with SIMD enabled can hold such instructions in library code it does not reach.
- Honest: the failure is loud, and the row (`docs/not-ported.md:68`) states all three
  differences. One point is less than honest: the message begins as Chicory's ("Machine doesn't
  recognize Instruction 0x...") although no instruction was executed. I recommend that the text
  say that Blaze refuses the module.
- Not blocking: a missing port, marked, ruled by root on 2026-12-22.

### F-5 (S3) funcref values

- Rust: `wasm.rs:784`, `:828`, `funcref_unsupported`. Row `docs/not-ported.md:67`.
- The call fails with a message that names Blaze's engine; a null funcref still works. The
  Chicory lines the row cites come from a javap line table and cannot be checked at the pin
  (no Chicory source there). Honest.

### F-6 (S3, harness) `add_minimal_rules` keeps Bazel's Starlark toplevels

- Rust: `crates/blaze_sky_top/src/testing/test_rule_class_provider.rs:~96` (the second PORT
  note). Java's minimal provider has only the bootstraps of CoreRules, PlatformRules and
  ConfigRules (test `TestRuleClassProvider.java:111`).
- Effect: a test that expects a symbol to be absent from a minimal provider's environment would
  pass or fail differently. Declared in the code; no row.

### F-7 (S3) NFC with Unicode 18 tables

- Rust: `jdk_http_auth.rs` `encode` (`:~886`). Row `docs/not-ported.md:65`.
- For a Digest user name, realm or nonce with a character whose normalisation changed after
  Unicode 16, the digest differs from the JDK's and the proxy would refuse it. Declared, ruled,
  and a test asserts the crate's Unicode version. I could not check the count of 68 code points
  or the JDK's Unicode version without running anything; I take neither as verified.

### S4

- F-8: row `docs/not-ported.md:66` (`Object.toString`) says the fallback applies to a class
  "with no `toString` of its own". The code (`attr_module.rs:1885`) also gives the repr for a
  class that has its own `toString` which Blaze has not ported. The row should say so.
- F-9: T-2 and T-3 have PORT notes in the code but no row in `docs/not-ported.md`.
- F-10: `crates/blaze_runtime/tests/trim_test_configuration_test.rs:98` to `:133` (eight
  ignores): the reason is true for the `analysis_common` fixture, but
  `get_skyframe_evaluated_target_keys` exists since this range in blaze_sky_top's harness
  (`build_view_test_case.rs:1638`), and the Java class extends `AnalysisTestCase`. The reason
  could name that as the way.
- F-11: `crates/blaze_runtime/src/runtime.rs:1346` keeps a comment "not ported" for
  blazeStartup, package factory, project files and query helpers without a marker (older than
  the range; reworded in it). It is one of the things the count does not see.

## Text, order or format only (not blocking)

- T-1: `java_object_to_string` (`blaze_packages/src/starlark_defs/attr_module.rs:1885`) prints
  the Starlark repr where Java prints `<class>@<identity hash>` (sites 4, 12, 13). Row present.
- T-2: `starlark_java_hash_code` (`blaze_config/src/transitions.rs:~497`) uses the identity
  hash for Depset, StructImpl, StarlarkInfoWithSchema, StarlarkProvider, SelectorList,
  StarlarkFunction and the rule, aspect and attribute objects, whose Java classes compute a
  value hash. Only the hex digits of a printed transition that holds such a value differ. The
  comment lists the classes with their Java lines.
- T-3: the text after `java.lang.NullPointerException: ` for a wrapper merged from `null`
  (`blaze_protos/build.rs:~690`). The test compares the prefix only for these two lines and
  counts them (`tests/json_parse_errors_test.rs`, `declared_npe_text == 2`); the oracle's text
  stays in `expected.txt:139`.
- T-4: the SIMD message has wasmparser's operator name and no operands, depth or labels.

## Ignored tests

The 15 added ignores, all read:

| Lines | Reason | Result |
|---|---|---|
| `blaze_bzlmod/tests/module_file_function_test.rs:287` | Skyframe restarts; the blocking evaluator never restarts | true at this commit (decision 15:12, stage 0b) |
| `blaze_packages/src/attribute/tests_mappers.rs:151`, `:155`, `:159`, `:163` | no hook for a test-only rule class | untrue: F-2 |
| `blaze_runtime/src/commands/bep.rs:3962`, `:4004` | network: `--bes_backend=does.not.exist:1234` | true (test `BazelBuildEventServiceModuleTest.java:255`, `:263`; only `inprocess` goes to the fake server, `:141`) |
| `blaze_runtime/tests/trim_test_configuration_test.rs:98` to `:133` (eight) | needs `getSkyframeEvaluatedTargetKeys` in the `analysis_common` fixture | true as written; F-10 |

Un-ignored tests compared with the Java test line by line (20): assertions the same, expected
values Java's.

- `blaze_packages/tests/attribute_mapper_test.rs` (9): `test_get_possible_values_direct_attribute`,
  `test_get_possible_values_configurable_attribute`, `test_visitation_configurable_attribute`,
  `test_get_attribute`, `test_configurability_check`, `test_visit_labels`,
  `test_get_configurability_keys`, `test_get_merged_values`,
  `test_merged_values_with_concatenated_selects`. Note: the two `containsExactly ... inOrder`
  checks are kept in order; `containsExactly` without order is compared sorted.
- `blaze_sky_top/src/tests/analysis_caching_test.rs` (4): `test_second_run_all_cache_hits`,
  `test_dependency_all_cache_hits`, `test_superset_not_all_cache_hits`,
  `test_get_skyframe_evaluated_target_keys_omits_cached_targets`.
- `blaze_sky_top/src/tests/starlark_attr_transition_provider_test.rs` (1):
  `starlark_split_transition_required_fragments`.
- `blaze_remote/tests/bulk_transfer_exception_test.rs` (2):
  `should_provide_generic_message_if_only_null_messages`,
  `should_ignore_null_messages_when_getting_message`.
- `blaze_repo_fetch/tests/proxy_helper_test.rs` (2): `test_non_proxy_hosts_exact_match`,
  `test_non_proxy_hosts_wildcard_suffix` (the property is set on a fresh `JvmNetState` instead
  of `System.setProperty`).
- `blaze_runtime/tests/local_instrumentation_output_test.rs` (2): the two `fail_to_build_when_missing_*`.

Read on the Rust side only (3): `test_non_proxy_hosts_wildcard_prefix`,
`test_option_conversion_cpu`, `test_compilation_mode_readable_in_starlark_transitions` (bodies
unchanged in the range).

Removed stubs checked for their target (5): the five `test_symlink_to_*` stubs of
`blaze_actions/tests/symlink_action_test.rs`; the tests they name exist in
`blaze_exec/tests/analysis_actions_execute_test.rs:622` to `:694`. Their bodies were not compared.

No expected value taken from Blaze's own output was found in the sample. Two new tests are
Blaze's own and say so (`analysis_test_transition_range_setting_prints_as_java_collection`,
which cites an oracle probe; the record printers of `blaze_repo_rules/src/debug_print.rs`).

## Rows of 2026-12-22 in `docs/not-ported.md` at `62fa38c2`

| Row | Result |
|---|---|
| `:64` `registerDependencies` | not mine (engine reviewer) |
| `:65` NFC, Unicode 18 | consistent with the code; figures not verified (F-7) |
| `:66` `Object.toString` | true, understated (F-8) |
| `:67` funcref | consistent with the code; Chicory lines not checkable |
| `:68` SIMD | true to the code, all three differences stated (F-4) |
| `:72` `java.util.Scanner` | false in its stated fact: F-1 |

Rows added after `62fa38c2` (bzl inlining, `causeCycle`, the zip assertion) were not read.

## Renamed gaps

Added lines outside test code with `panic!(`, `unreachable!(`, "not ported", `Default::default()`
and empty bodies were listed and each was read. The added `panic!` calls stand for Java
exceptions with Java's message (`configured_target_and_data.rs:196`, `:204`;
`profiler_init.rs:245`, `:250`, Java `LocalInstrumentationOutput.java:136`; a test action in
`action_execution_function.rs:3616`). The one added empty body,
`abstract_file_write_action.rs:86` `after_write`, is Java's empty hook
(`AbstractFileWriteAction.java:92`). The `unreachable!` calls are sites 1, 3, 4, 5, 17, 18.

## Not read

- `crates/blaze_skyframe` (by instruction).
- `jdk_http_auth/md2.rs` and `sha3.rs` line by line, and the recordings `http-407ntlm2-host-*`
  and `http-407digest*`; the 89 recordings are said to be read by a test, which I did not run.
- The oracle dumps and probe files cited in comments (`~/.cache/blaze/work/server-5/...`,
  `query-6/...`).
- Chicory and wasmi sources; the wasm tests added in the range beyond their first lines.
- Most of the roughly 5,000 added lines of test bodies and test data outside the sample; the
  execution owner's seven steps (`afterWrite` users, `spend_cpu_time`, Skyfocus lookups) and
  the moved `ConfiguredRuleClassProviderBuilder` (`blaze_sky_top/src/rule_class_providers.rs`)
  beyond what the sites needed.
- About 70 of the 95 removed ignore lines: many are removed duplicate stubs, of which I checked
  one file.
