# Responses to the review of checkpoint 47's small ports (2026-12-02)

# Item 2

Implementer of the execution area (thread exec-5). The code is in checkpoint 49 (`db05062e`); probes
with `~/.cache/blaze/work/exec-5/bin/blaze` (sha256 `4b6597eea29e9fb7...`) and the oracle, one
server per side for the series, `--jobs=4`. Scripts and outputs in `~/.cache/blaze/work/exec-5/`
(`cyc.sh`, `cyc-<side>-<n>.txt`, workspace `cyc-ws`).

## C-1. Cycles reported under another top-level key and in another order

Fixed: `processErrors` iterates `result.errorMap()` in Java's `HashMap` order.

- `skyframe_error_processor::error_map_in_java_order`: the `EvaluationResult.Builder` of the
  `ParallelEvaluator` fills a `new HashMap<>()` in root order, and
  `AbstractInMemoryMemoizingEvaluator.evaluate` copies it with `mergeFrom` (`putAll` into another
  new `HashMap`, pre-sized). That is the replay the Skymeld port already had for the result's values
  (`getExclusiveTests`), moved from blaze_runtime to `blaze_sky_top/src/java_result_map_order.rs`
  (it was checked against the oracle's server with jdb for the hash codes and table sizes). Both
  paths use it: `process_analysis_errors` (without Skymeld) and `process_errors_with_execution`
  (Skymeld, with the build's `TopLevelArtifactContext` flags that `BuildDriverKey.hashCode` reads,
  passed in `MergedAnalysisAndExecutionArgs`).
- Hash codes ported (`// PORT: java-hash-order` at the function): `ConfiguredTargetKey`
  (`computeHashCode`: label, `BuildOptions.hashCode` = `31 + checksum().hashCode()`, execution
  platform label, the rule-transition flag), `BuildDriverKey` of a configured target
  (`Objects.hash(actionLookupKey, topLevelArtifactContext, explicitlyRequested)`), with `Label`,
  `PackageIdentifier`, `RepositoryName`, `TopLevelArtifactContext`.
- Not reproducible, ruling asked: the `AspectKey` / `TopLevelAspectsKey` of a Starlark aspect.
  `StarlarkAspectClass.hashCode()` is `hashObjects(extensionKey, exportedName)`
  (`packages/StarlarkAspectClass.java:69`), and the extension key's `BzlLoadValue.Key.hashCode()` is
  `hashObjects(getClass(), getLabel())`: the identity hash of a class, drawn per JVM. Such keys are
  put after the others, in root order. (blaze_cquery uses fixed stand-ins for the same identity hash,
  0xBAD and 0xBAE, without a recorded ruling; if root rules for those, the same function can serve
  here.) An oracle run with two fresh servers on an aspect error map is owed with the ruling.
- Also checked: the other iterations in `skyframe_error_processor.rs` go through the same ordered
  list. The error processing of the path without Skymeld after execution
  (blaze_runtime `commands/build.rs` `process_execution_errors`) still iterates in root order: Java
  iterates the error map of the evaluation of completion and artifact keys
  (`SkyframeBuilder.buildArtifacts`), while Blaze builds through `BuildDriverKey`s there, so the
  replay needs the `TargetCompletionKey` hash and that mapping. Open; it decides the order of the
  keep-going warnings and cycle paths of a failing execution without Skymeld.

Evidence: the C-1 workspace (`top2 -> x -> y -> {z -> y, w -> w2 -> w}`, `s -> s`, `top2` reaching
`x` through `tools`) and `build -k` with the four orders `//c:x //c:top2 //c:s //c:w`,
`//c:w //c:s //c:top2 //c:x`, `//c:s //c:top2 //c:w //c:x`, `//c:top2 //c:x //c:w //c:s`: the oracle
prints the same output in all four (paths from `//c:top2 (exec)`, warnings top2, s, then the
others); Blaze prints the oracle's text in all four, in server mode and with one process per
command.

The reviewer's eleven commands were not recorded, so they were rebuilt from the review's list:
`build //c:s` (self edge), `build -k //c:y` (two cycles below one target), `test //t:ts1`,
`test -k //t:ts1 //t:ok`, `build //t:ts1` (test_suite cycles), `query 'deps(//c:x)'`,
`cquery 'deps(//c:x)'`, `query 'tests(//t:ts1)'`, `query //l:g` and `build //l:g` (a `.bzl` load
cycle). Server mode: all equal the oracle (text, reporter order, exit code). One process per
command: all equal except `cquery`, where Blaze cold reports one cycle and the oracle server, warmed
by the ten commands before, two; the oracle cold (fresh server after `clean --expunge`) reports one
as well (`cq-bazel-cold.txt`).

## C-2. The fallback cycle text prints keys with `{:?}`

Checked by a scan of every `impl Key for <T>` in `crates/` against `T`'s definition in the same
file (a `#[derive(Debug)]` without a hand-written `impl Debug`; a key type defined in another file
than its `impl Key` is not covered by the scan): every key type has a hand-written `Debug` (the
ported `toString`) except one, `WorkspaceStatusKey` (blaze_analysis `analysis_services.rs`,
derived `Debug`). Its Java class, `WorkspaceStatusValue.BuildInfoKey`
(`skyframe/WorkspaceStatusValue.java:55`), has no `toString`, so Java prints `Object.toString()`:
`com.google.devtools.build.lib.skyframe.WorkspaceStatusValue$BuildInfoKey@` followed by the
identity hash in hex, which differs from one server to the next. Not changed; ruling asked (the same
question as the aspect keys above). `SkyKey`'s own `Debug` forwards to the key's.

# Item 1

By the analysis/metrics implementer (ea-8), in the working tree after `f4a50c6`.

**P-1: fixed.** `OutputGroupInfo.equals` (`crates/blaze_analysis/src/providers/output_group_info.rs`)
is now `StructImpl.equals` (`StructImpl.java:98`):
- Same class, equal field-name sets, and per group `getValue` compared with `Depset.equals`. The
  memo of native sets gives the same nested set the same depset identity.
- `EmptyFiles` keeps its own `equals` (`OutputGroupInfo.java:395`, group-name sets). It gives the
  same answer.

`write_hash` follows `StructImpl.hashCode` for the non-empty representations: the sorted names and
each depset's identity hash. Probe cases 6, 7, 10, 11, 12 and 15 equal the oracle:
`OutputGroupInfo(a = d) == OutputGroupInfo(a = d)` is `True`, the dict lookup finds the key, and
`depset([OutputGroupInfo(), OutputGroupInfo()])` has one element.

**P-2: fixed.** `Display`/`repr` print `struct(` with the sorted fields (`StructImpl.java:139`).
Cases 8 and 9 and error case e4 (`duplicate key: struct()`) equal the oracle.

**P-3: fixed.**
- `TemplateVariableInfo` and `ConfigFeatureFlagProvider` hash by identity
  (`TemplateVariableInfo.java:74`, `ConfigFeatureFlagProvider.java:146`). Cases 14, 16, 38 and 39
  equal the oracle.
- The pass over all native infos (below) found a related gap. The platform infos,
  `TemplateVariableInfo`, `FeatureFlagInfo` and `IncompatiblePlatformProvider` did not say they are
  immutable (`NativeInfo.isImmutable`, `NativeInfo.java:58`; `IncompatiblePlatformProvider.java:135`).
  So `depset([TemplateVariableInfo(...)])` failed with "depset elements must not be mutable
  values", where the oracle accepts it. They now do.

**P-4: fixed.** `DefaultInfo`'s `Display` writes `struct(` (`NativeInfo.toString` is
`Starlark.repr`, `NativeInfo.java:140`). Error case e1 (`duplicate key: struct(data_runfiles =
None, ...)`) equals the oracle. The two markers citing `StructImpl.java:269` were corrected (S4).

**P-5: fixed with review item M-4.**
- Equality, hashing and `repr` of `MaterializedDepsInfo` go through `NativeInfo.getLegacyFields`,
  as in Java, and reading `deps` is now ported. An empty list reads as `[]`.
- For a non-empty list Java's `Starlark.fromJava` copies the `Either` objects with
  `StarlarkList.copyOf`. It rejects them (`InvalidStarlarkValueException`), and Bazel crashes:
  oracle `FATAL: bazel crashed due to an internal error`, exit 37,
  `invalid Starlark value: class com.google.devtools.build.lib.util.Either$LeftEither`.
- Blaze fails the same way: a panic with that text, exit 37 (probe
  `~/.cache/blaze/work/ea-8/mat-run.sh`, target `//:reader`).
- Cases 30 to 34 of probe 1 equal the oracle (`struct(deps = [])`, `range(0)` accepted, `==`,
  dict lookup).

**Pass over every native info class.** Each class in blaze_analysis and blaze_rules was compared
with its Java class for `equals`, `hashCode`, `isImmutable`, `repr`/`str` and the `Display` that
error texts use. Changes besides the above:
- `platform_common.ToolchainInfo` (a `StructImpl`) compared its fields in insertion order. Java
  compares the field-name sets, then the values by name. `ToolchainInfo(a = 1, b = 2) ==
  ToolchainInfo(b = 2, a = 1)` is now `True` (case 18).
- `AnalysisTestResultInfo` printed `<unknown object ...>`. Java uses `Info.repr` (it implements
  `Info`, not `NativeInfo`): `<instance of provider AnalysisTestResultInfo>` (case 37).
- `AnalysisTestResultInfo`, `AnalysisFailureInfo` and `AnalysisFailure` claimed to be deeply
  immutable. Java keeps `StarlarkValue.isImmutable` false for them. The oracle rejects
  `depset([AnalysisTestResultInfo(...)])` as a mutable element, and Blaze now does too.
- `IncompatiblePlatformProvider` (a Java record, `isImmutable` true) compared by identity and
  could not be hashed. It now uses record `equals`/`hashCode` (configured targets by identity).
- `JavaPluginInfo` (native, from `java_plugins_flag_alias`) printed `JavaPluginInfo(...)`. It now
  uses `NativeInfo.repr`. Its `JavaPluginData` uses `StarlarkValue.repr` with the AutoValue class
  name. It gets AutoValue `equals`/`hashCode` over `plugins`, `apiGeneratingPlugins` and
  `providerType`. Not probed: no Starlark rule at the pin builds one.
- Read and found equal: `RunEnvironmentInfo`, `ExecutionInfo`, `InstrumentedFilesInfo`,
  `PackageSpecificationInfo`, `ConstraintSettingInfo`, `ConstraintValueInfo`, `PlatformInfo`,
  `ToolchainTypeInfo`, `AnalysisFailureInfo` (`Info.repr`).

**Evidence.** Both probes ran on both sides: the oracle against a Blaze binary of the working
tree, one workspace and output base per side, `--jobs=4`, servers shut down.
- Probe 1: `~/.cache/blaze/work/ea-8/prov-run.sh`, 40 cases plus 7 error targets, the reviewer's
  categories. `prov-oracle.txt` and `prov-blaze.txt` are identical.
- Probe 2: `prov2-run.sh`, 18 cases and 7 error targets. It covers platform infos, depsets of
  infos, cross-type equality, `ctx.fragments` as a dict key and depset element, `{ctx: 1}`,
  `depset([ctx])`, `print(dep)` and `dep.nonexistent`. Its output equals the oracle's line for
  line; only the interleaving of the `--keep_going` targets' events differs (compared sorted).
- Two more classes found in the pass and fixed:
  - `RuleConfiguredTarget.debugPrint`: `print(dep)` shows
    `<target //:gen, keys:[InstrumentedFilesInfo, OutputGroupInfo]>`. It was `str()`.
  - `getErrorMessageForUnknownField` of `RuleConfiguredTarget`. Ported, but by default the
    deprecation error of the field syntax comes first, on both sides.
- `FragmentCollection.isImmutable` (true, while a subrule's collection keeps false) and
  `StarlarkRuleContext.isImmutable` (only while locked for a subrule) are ported: they set
  hashability and the depset-element check.

# Item 2, continued

Implementer of the execution area (thread exec-6), on HEAD `3cea6739` with other agents' work in
progress; binary `~/.cache/blaze/work/exec-6/bin/blaze` (sha256 `d7fbcca0e26a99b5...`). Scripts and
outputs in `~/.cache/blaze/work/exec-6/` (`c1nm.sh`, `c1nm-<side>-<n>.txt`, workspace `c1-ws`).

## C-1 on the path without Skymeld: the error map after execution

C-1 complete. `process_execution_errors` (blaze_runtime `commands/build.rs`) now iterates the
error map of Java's `SkyframeExecutor.buildArtifacts` evaluation in its `HashMap` order
(`non_merged_execution_error_map_in_java_order`, `// PORT: java-hash-order`): Java's roots are the
artifact keys, a `TargetCompletionKey` per target (`willTest` for tests), an `AspectCompletionKey`
per top-level aspect and a `TestCompletionKey` per parallel test; Blaze evaluates a
`BuildDriverKey` per target, which requests those same completion nodes, so each Java error entry
is the completion node done in error in Blaze's graph (the driver's own error stands for the first
of them when an aborted `--nokeep_going` evaluation left none done). Hash codes added in
`blaze_sky_top/src/java_result_map_order.rs`: `TargetCompletionKey` and `TestCompletionKey`
(AutoValue: `h = 1; h *= 1000003; h ^= property` in constructor order). The `AspectCompletionKey`
of a Starlark aspect and the workspace-status artifact keys (owned by `BUILD_INFO_KEY`, identity
hash) are put after the other keys in root order, per root's ruling of 2026-12-03 (Bazel's own
order of those differs per JVM). The other evaluations of this path (an exclusive test: one root;
the coverage report: artifact roots) keep their error map as it is.

What this decides: with `--keep_going`, which equally important execution failure becomes the
build's `FailureDetail` (`chooseMoreImportantWithFirstIfTie`: BEP `buildFinished.failureDetail`,
the failure detail file), and the order of keep-going cycle reports and warnings.

Evidence (`c1nm.sh`, one output root per side, `--jobs=4`; oracle server; Blaze in server mode and
with one process per command), 10 commands per mode, without and with Skymeld:

- the reviewer's C-1 workspace, `build -k` in the four target orders: text equal to the oracle line
  for line, both modes, both Skymeld settings.
- four failing genrules (`//e:ea`..`//e:ed`) and an `sh_test //e:tbad` whose source
  is a failing genrule, so Java has both its target and its test completion key in error), `build -k`
  in three target orders and `test -k` in two: the oracle names `//e:ea` in the failure detail in all
  three orders without Skymeld (and `eb`, `ed`, `ed` with Skymeld); Blaze names the same target in
  every case, both modes. The error lines are the same set; their order follows which action fails
  first (it varies on the oracle too). Before this change (exec-5's binary, `c1nm-old.txt`) Blaze
  named `//e:ea`, `//e:tsrc`, `//e:ec`: the command-line order.
- one difference, not in this path: `build //e:ea //e:eb` without `-k` with Skymeld: the oracle
  aborted before `//e:ea` failed and printed one action error, Blaze printed both (both actions
  failed before the abort reached them); a race between two failing actions.

## Rulings applied (2026-12-03)

- Starlark aspect keys in the error map (C-1): kept after the other keys, in root order, on both
  error paths (`skyframe_error_processor::error_map_in_java_order` and, without Skymeld,
  `non_merged_execution_error_map_in_java_order` in blaze_runtime `commands/build.rs`), each with a
  `// PORT: java-hash-order` note stating root's ruling. No oracle run with two fresh servers was
  made; the Java source shows the identity hash (`BzlLoadValue.Key.hashCode` =
  `hashObjects(getClass(), getLabel())`, through `StarlarkAspectClass.hashCode`).
- `WorkspaceStatusKey` in the fallback cycle text (C-2): its `Debug` is now Java's
  `Object.toString()`: `com.google.devtools.build.lib.skyframe.WorkspaceStatusValue$BuildInfoKey@`
  followed by hex digits of this process's own (the address of a static), declared with a PORT note
  in blaze_analysis `analysis_services.rs` (outside my crates); Bazel's digits differ per JVM too.

# Round 2, item 1

Fixer: ea-8. Tree: HEAD `d2cd153` plus the uncommitted working tree of 2026-12-03 ~17:40; binary
`~/.cache/blaze/work/ea-8/blaze-bin` (built 17:36 from that tree).

## P-6 (S1): `print()` of FilesToRunProvider, runfiles and Args

Fixed, together with every other `debugPrint` override at the pin
(`grep -rn "void debugPrint"`; the two `debugPrint(PrintStream)` of `BuildConfigurationValue` and
`SkyValue` are the Skyframe dump, not Starlark):

| Java override | Rust |
| --- | --- |
| `RuleConfiguredTarget.debugPrint` | blaze_analysis `configuredtargets/target_value.rs` (round 1) |
| `FilesToRunProvider.debugPrint` | blaze_analysis `providers/file_provider.rs` `files_to_run_debug_print` |
| `FileProvider.debugPrint` | same file, `file_provider_debug_print` |
| `Runfiles.debugPrint` | blaze_analysis `providers/starlark_runfiles.rs` `runfiles_debug_print` |
| `Args.debugPrint` | blaze_actions `analysis/starlark/args.rs` `args_debug_print` |
| `FeatureConfigurationForStarlark.debugPrint` | blaze_rules `cpp/starlark_values.rs` |
| `TypeCheckedTag.debugPrint`, `TypeCheckedTag.SortKey.debugPrint` | blaze_repo_rules `bzlmod/starlark_bazel_module.rs` |
| `Facts.debugPrint` | blaze_repo_rules `bzlmod/facts.rs` |
| `Label.debugPrint` | blaze_starlark `printer.rs` (unchanged) |

The hook (`blaze_starlark::printer::DebugPrintFn`) now takes the printing thread's heap
(`fn(Value<'v>, Heap<'v>) -> String`), because `FilesToRunProvider`, `Runfiles` and `FileProvider`
print the depsets and files they hold with `printer.debugPrint`. The note in `args.rs` is gone.
The cc, tag, sort_key and Facts values used to bend `str()` to the debug form; `str()` is Java's
again (the oracle: `str(tag)` is `<unknown object com.google.devtools.build.lib.bazel.bzlmod.TypeCheckedTag>`,
`print(tag)` is `'tg' tag at .../MODULE.bazel:3:7`).

`Args.debugPrint` builds the command line of the Args as it stands. Blaze's command line holds
frozen values, so `MutableArgs.build` is now one function over the recorded calls with a value
converter (`build_command_line`); the debug printer converts an unfrozen value directly (strings,
`File`s, labels, roots) or by its Java `toString` (what the command line expands it to). A
`map_each` function of an Args that is not frozen yet is `unported!` (the command line would call
it from the printer). Java's `testPrintArgs` is ported: blaze_actions
`tests/args_debug_print_test.rs`.

## P-8 (S1): runtime class name of `files_to_run`

Fixed (`file_provider.rs` `Display`): `FilesToRunProvider` for the plain kind,
`FilesToRunProvider$SingleExecutableFilesToRunProvider`, `FilesToRunProvider$FullFilesToRunProvider`
(the class `FilesToRunProvider.create` picks). Oracle: a genrule executable gives
`$SingleExecutableFilesToRunProvider`, an executable Starlark rule (with or without runfiles)
`$FullFilesToRunProvider`.

## P-7 (S2): `ctx.configuration` hashable

Fixed (`starlark_configuration.rs`): no `write_hash`, no `DeeplyImmutable` (Java's
`isImmutable` is the default false). `{ctx.configuration: 1}` gives `unhashable type:
'configuration'`, `depset([ctx.configuration])` `depset elements must not be mutable values`,
`==` still compares.

## Evidence

`~/.cache/blaze/work/ea-8/p6-run.sh` (workspace `p6/`): 18 targets `--keep_going --nobuild`, the
module extension of `ext/` with two tags; output sorted, paths replaced. Oracle and Blaze equal,
line for line (`p6-oracle.txt`, `p6-blaze.txt`): `print`/`repr`/`str` of `files_to_run` (plain,
genrule executable, Starlark executable without and with runfiles), `print`/`repr` of runfiles
(with files, symlinks and root symlinks; empty), `print`/`repr`/`str` of Args (strings and a
file; ints, a bool, `format`, `add_joined`, `None`, a label, a root; a depset with `before_each`,
`uniquify`, `terminate_with`), `fail(args, runfiles)`, the three `ctx.configuration` cases, and
`print`/`str`/`repr` of a module extension tag.

Not probed: `FeatureConfiguration` (needs a C++ toolchain), `Facts`, `sort_key`, `FileProvider`
(not reachable from Starlark at the pin).
