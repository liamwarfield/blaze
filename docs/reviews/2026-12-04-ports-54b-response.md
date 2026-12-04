# Response: review of the test ports at 54b, item 4

Fixer: ea-8 (Analysis 2). Review: `docs/reviews/2026-12-04-ports-54b.md`, item 4 (PASS at
`2a0c6b0`). Tree: HEAD `d6f337c2` plus the uncommitted working tree of 2026-12-04, ~01:30.

## F4-1 (S2): `test_sharded_test_outputs` stood for a real class

Fixed. `TestActionBuilderTest` (`src/test/java/com/google/devtools/build/lib/analysis/test`) has
29 test methods at the pin (`grep -c '^  @Test$'` gives 29). The review's 33 is the count of the
text `@Test`, which also matches the four `@TestParameter` annotations (lines 600, 601, 679, 680).

Those annotations belong to two parameterised methods,
`testFirstExecPlatformWithLegacyTestToolchain` (line 599) and
`testExecPlatformMatchesTargetConstraintsWithDefaultTestToolchain` (line 678). Each runs over
`targetOs` in {linux, macos} × `targetCpu` in {x86_64, aarch64}, so JUnit runs 27 + 2 × 4 = 35
cases. None of the 29 methods is ported under another name: no crate names the class.

Each method has one placeholder. A parameterised one is split into a test per parameter value
when it is ported, as `transformFile_*` and `testStringSetFlag` were in `StarlarkRuleContextTest`.

The new file blaze_sky_top `src/tests/test_action_builder_test.rs` has one ignored placeholder
per Java test method:
- its snake_case name;
- a `// Java: …TestActionBuilderTest.java:<line> TestActionBuilderTest.<method>` marker;
- `#[ignore = "not ported: TestActionBuilderTest.<method>"]`.

The deleted placeholder's name `testShardedTestOutputs` does not exist at the pin, so the new
placeholders are named from the Java methods themselves. The other six deleted placeholders cited
Java tests that do not exist at the pin (`TestRunnerActionTest`, `RuleConfiguredTargetBuilderTest`,
`InstrumentedFilesCollectorTest`, `LocationExpanderTest.location`/`locations`), as the review
found. `LocationExpanderTest` (7) and `LocationFunctionTest` (13) are ported in blaze_analysis
`rule/location_expander.rs`, `RuleContextTest` (7) in blaze_sky_top `src/tests/rule_context_test.rs`.

## F4-2 (S3): 128 cases of `StarlarkRuleImplementationFunctionsTest` without a placeholder

Fixed. The 128 Java cases without a Rust test now have ignored placeholders in blaze_sky_top
`src/tests/starlark_rule_implementation_functions_test.rs`, in the form above
(`#[ignore = "not ported: StarlarkRuleImplementationFunctionsTest.<method>"]`, with markers). The
file now holds 25 ported cases and 128 placeholders, 153 in all, the count of the Java class's
test methods. Porting them is part of the analysis-core work.

The placeholders were generated from the pinned Java file (`~/.cache/blaze/work/ea-8/placeholders.py`):
every `@Test` method whose snake_case name is not already a Rust test there.

## F4-3 (S4): scratch files not transcribed from the pinned text

Noted. The 49 files in 39 cases will be transcribed from the pinned file when those cases are
next touched (recorded in my STATE.md).

### F4-3 update (2026-12-04 ~04:00)

Done. The tool `~/.cache/blaze/work/ea-8/transcribe_scratch.py` pairs each ported case's
`scratch.file` calls with the pinned Java's calls of the same path:
- it reads both plain string literals and Java text blocks (incidental indentation stripped);
- where the text with whitespace removed is equal but the lines differ, it replaces the Rust lines
  with the Java lines.

In `StarlarkRuleContextTest` it rewrapped 56 files in 43 cases. That is more than the review's 49
in 39, because the review's script could not compare 89 files built with concatenation or text
blocks. A second pass finds nothing left. The one remaining token difference is the declared
`fake_cc_library` change (`set_up_attribute_error_test`, `test/macros.bzl`).

The same tool finds nothing to rewrap in `StarlarkRuleImplementationFunctionsTest` or
`RuleContextTest`.

The focused run after the change, on the working tree of 03:56, covered `starlark_rule_context_test`, `starlark_rule_implementation_functions_test`,
`rule_context_test`, `test_action_builder_test`, `java_result_map_order` and the semaphore test:
244 passed, 0 failed, 136 ignored.
