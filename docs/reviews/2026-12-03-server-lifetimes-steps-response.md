# Response: server lifetimes and step-count wiring (review 2026-12-03, commit 94787e8)

Implementer: server-5 (Opus 5.5). Tree: HEAD a65d3e86 plus uncommitted work. Binary for the
oracle comparison: `~/.cache/blaze/work/server-5/blaze-rel` (release build of that tree, 2026-12-03).
Oracle: `~/.cache/blaze/oracle/bazel-9.3.2-linux-x86_64`. Probe: `~/.cache/blaze/work/server-5/probe-st.sh`
(workspace `ws9`, one output root per side, `--max_idle_secs=60`, shut down at the end);
records `probe-st-bazel.txt` and `probe-st-blaze.txt` in that directory.

## ST-1: the class of the limit's exception — fixed

Java's subclasses of `NoSuchPackageException` are kinds of one struct in Blaze
(`NoSuchPackageKind`, `crates/blaze_packages/src/exceptions.rs`). `PackageValidator.InvalidPackageException`
had no kind (a type alias), so it printed as its superclass.

- `NoSuchPackageKind::InvalidPackage` (PackageValidator.java:28) and its constructors
  `NoSuchPackageException::invalid_package` / `invalid_package_with_detailed_exit_code`
  (PackageValidator.java:29, :33).
- `NoSuchPackageKind::java_class_name` gives every kind's Java class name (`Class.getName()`, so
  `PackageValidator$InvalidPackageException`); `no_such_thing_java_class_name`
  (`blaze_analysis/src/toolchains/toolchain_exception.rs`) uses it instead of its own match, so
  the four callers that print `Throwable.toString` (toolchain type, platform, constraint value,
  build-setting lookups) print the class of every kind.
- `PackageFactory.afterDoneLoadingPackage` (`package_factory.rs`, PackageFactory.java:389) throws
  the new kind. Blaze has no other package validator (only `NoopValidator`), so this is the
  only place that throws it.
- The other subclasses at the pin: `BuildFileNotFoundException`,
  `BuildFileContainsErrorsException`, `InvalidPackageNameException` and `RepositoryFetchException`
  already had kinds and print their own names (now from the one table).
  `PackageValidator.InvalidPackagePieceException` extends `NoSuchPackagePieceException`, not
  `NoSuchPackageException`. Blaze throws its superclass (PORT note in `package_factory.rs`). Its
  class never prints: the oracle wraps it into a plain `NoSuchPackageException` on the way to the
  package ("cannot compute package //e: no such package piece <...>"). In `build -k` under lazy
  expansion the oracle prints `ERROR: com.google.devtools.build.lib.packages.NoSuchPackageException:
  no such package '@@bazel_tools//tools': cannot compute package @@bazel_tools//tools: no such
  package piece ...`, and Blaze prints the same.

Oracle against Blaze (`build --nobuild -k --jobs=4 --max_computation_steps=1 //e:all`, with and
without `--experimental_lazy_macro_expansion_packages=*`): every line is the same, including
`ERROR: com.google.devtools.build.lib.packages.PackageValidator$InvalidPackageException: no such
package '@@bazel_tools//tools': BUILD file computation took 41 steps, but --max_computation_steps=1`.

## ST-2: `existing_rule()` / `existing_rules()` under lazy macro expansion — fixed

`StarlarkNativeModule.existingRule` (StarlarkNativeModule.java:443) and `existingRules` (:515)
fail with "under lazy macro expansion, existing_rule[s]() is supported only in finalizer macros"
when the thread's `TargetDefinitionContext` is a `PackagePiece.ForBuildFile.Builder`
(`crates/blaze_packages/src/build/starlark_native_module.rs`). The two PORT notes that said
"not ported" are gone.

Oracle against Blaze, all the same (`query --output=label`, lazy = `--experimental_lazy_macro_expansion_packages=*`):

| Case | Oracle and Blaze |
|---|---|
| lazy, legacy macro calls `existing_rules()` | traceback, "Error in existing_rules: under lazy macro expansion, existing_rules() is supported only in finalizer macros", "cannot compute package //a: error in top-level package piece defined by //a:BUILD", exit 7 |
| lazy, legacy macro calls `existing_rule("x")` | the same for `existing_rule`, exit 7 |
| lazy, finalizer calls both | `//c:f //c:s //c:x`, exit 0 |
| lazy, symbolic macro calls `existing_rules()` | "existing_rules() can only be used while evaluating a BUILD file, a legacy macro, or a rule finalizer", "error in package piece for macro //d:y defined by //a:defs.bzl%symcall", exit 7 |
| eager, the four packages | `//a:l1 //a:l1_s`; `//b:l //b:x`; `//c:f //c:s //c:x`; the symbolic-macro error, exit 7 |
| `build --nobuild` lazy `//a:all` | the error, "Skipping '//a:all': ... Package 'a' contains errors", exit 1 |
| `query --max_computation_steps=5` lazy `//e:all` | "no such package 'e': cannot compute package //e: no such package piece <PackagePieceIdentifier.ForBuildFile pkg=//e>: BUILD file computation without expanding symbolic macros took 40 computation steps, but --max_computation_steps=5", exit 7 |

(In the record the oracle's last line for lazy `//a:all`, `ERROR: Evaluation of query "//a:all"
failed`, was cut by the probe's `head -12`: three " no actions running" progress lines took its
place. The oracle prints that line for `//b:all` and `//d:all`, and Blaze prints it for all three.)

### Sweep

- `StarlarkNativeModule.java`: every `Starlark.errorf` / `new EvalException` text (lines 115, 225,
  446, 518, 556, 558, 590, 600, 604, 610, 665, 878) is now in `starlark_native_module.rs`.
- Package pieces (`PackagePiece`, `PackagePieceIdentifier`, `NoSuchPackagePieceException`,
  `TargetDefinitionContext`, `MacroClass`, `MacroInstance`, `Package`, `EvalMacroFunction`,
  `PackageFunction`, `PackagePieceValue`): a script compared every exception text with `crates/`.
  The only texts Blaze lacks are two internal `IllegalStateException`s ("Unexpected packageoid
  type: ", PackageFunction.java:643; "TargetDefinitionContext has undetailed error from ",
  TargetDefinitionContext.java:798), which Java throws only on a broken invariant.
  `PackagePiece.ForMacro.checkMacroNamespaceCompliance` (PackagePiece.java:376) has no Rust port.
  It is not reachable at the pin: `ConfiguredTargetFactory` calls it on `target.getPackageoid()`,
  and `TargetLoadingUtil.loadTarget` loads the full package even under lazy expansion
  (TargetLoadingUtil.java:44, the TODO for issue 23852). So analysis only reaches
  `Package.checkMacroNamespaceCompliance`, which is ported.

## Tests

- `crates/blaze_sky_loading/src/tests/lazy_existing_rules_oracle_test.rs` (new, oracle values in
  its header): `existing_rules_in_legacy_macro_fails_under_lazy_expansion`,
  `existing_rule_in_legacy_macro_fails_under_lazy_expansion`,
  `existing_rules_in_finalizer_under_lazy_expansion`,
  `existing_rules_in_legacy_macro_without_lazy_expansion`,
  `max_computation_steps_of_a_package_piece` (message and class `NoSuchPackageException`).
- `computation_steps_oracle_test.rs`: every over-the-limit case also asserts the class
  `PackageValidator$InvalidPackageException`.
- Focused runs: `blaze_sky_loading --lib` 715 passed, 0 failed, 101 ignored; `blaze_packages`
  (all its test targets) 469 passed, 0 failed, 156 ignored. No Java JUnit test covers either text
  (`grep` of `src/test` at the pin).

## Not blocking (L-1, L-2, L-3, FilesystemValueChecker +2, S2)

Not done in this round. They are next in order after this response.
