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
