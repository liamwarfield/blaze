# Review: what a server keeps (action cache, sandbox module, `info`), and the wiring of Starlark step counting

Date: 2026-12-03. Reviewer: read-only (Fable 5.2). Commit: `94787e8` (code commit `9dc69a3`), read
with `git show`, not the working tree. Binary: `~/.cache/blaze/work/root-runs/blaze-94787e8`.
Oracle: `~/.cache/blaze/oracle/bazel-9.3.2-linux-x86_64`. First review of both items.

| Item | Verdict at `94787e8` | Blocking |
|---|---|---|
| 2. Three lifetimes of a server | **PASS** | none |
| 3. Step counting, the wiring | **STOP** | ST-1, ST-2 |

Probes: `~/.cache/blaze/work/review-skymeld-3/` (`lib.sh`, `s2.sh`, `s3.sh`, `bep2.py`;
`out-<side>-s2.txt`, `out-<side>-s3.txt`, `java-<side>-s2.log`, `java-<side>-s3.log`). One
workspace and one output base per side, `--jobs=4`, `--max_idle_secs=60`, servers shut down,
output roots deleted. No Cargo, no tests run.

# Item 2: three lifetimes

## What I checked

Read: `execution_tool.rs` 400-470, 553-625, 900-990 (the held cache and its users),
`dispatcher.rs:445-462`, `workspace.rs:242`, `idle_tasks.rs:375-405`, `build_remote.rs:150-170`,
`sandbox_module.rs` 45-125, 146-262, 412-432, 462-595, `asynchronous_tree_deleter.rs`,
`execution_phase.rs:55-75`, `bazel_modules.rs:1640-1686`, `commands/info.rs` 55-170, 280-360, the
baseline lines of the `incremental.rs`/`skyframe_executor.rs` diff; Java `BlazeWorkspace.java`
99-150, 335-410, `ExecutionTool.java` 300, 399, 885-1000, `BuildTool.java` 428-437, 680-686,
`RemoteModule.java` 1276-1294, `SandboxModule.java` (whole lifecycle), `AsynchronousTreeDeleter.java`,
`InfoCommand.java` 170-290.

Not read: `commands/dump.rs` beyond its call, `commands/build.rs` (where the build's module runs
`after_command`), `executor_setup.rs`, the spawn runners, `SandboxStash`, the rest of `setup`.
Not exercised: a save that fails, a crash, the action-cache GC idle task (read only).

Session (28 commands, one server per side): `dump --action_cache` before any build; five builds
with edits between them, the third with `--sandbox_base=<dir>` and
`--experimental_sandbox_async_tree_delete_idle_threads=2`, then back; a failing action;
`--nobuild`; a loading failure; an analysis failure; `--nouse_action_cache` and the build after
it; `--spawn_strategy=local` twice; `processwrapper-sandbox` with idle threads 0;
`--sandbox_debug`; `dump`; `clean`; `dump`; a build; `info` (all keys, then two keys); a build.

Result: stdout, stderr and exit codes equal the oracle in every command, except `info`'s JVM
lines (declared). Also equal:
- the action cache statistics of every build in the BEP (hits, misses and reasons, whether a size
  and a load time are present: the load time only in the server's first build, nothing for
  `--nobuild`, the loading failure and `--nouse_action_cache`), the `dump` record count after
  each step (0 after `clean`), the strategy named in every summary line;
- the directories under the two sandbox bases after each step (the changed base is used and kept;
  `linux-sandbox` stays after `--sandbox_debug`; `sandbox_stash` goes with `clean`);
- java.log: the records of `SandboxModule`'s tree deleter per command (a new deleter where the
  trash base changes, `Finishing 4 pending` / `Finishing 1 pending`, `Resizing ... to 4` and
  `to 2` after every command including `info` and `clean`, none with idle threads 0, a new one
  after it), `Loading action cache` (first use, after `--nouse_action_cache`, after `clean`) and
  `Saving action cache`;
- `info`: the same records in the same order with the same node counts in the scan (diff
  awareness, the filesystem scan of 71 nodes, the tree deleter), twice.

So (a) the cache is loaded once per server, dropped by `--nouse_action_cache` at `initCommand`,
cleared and deleted by `clean`, loaded and kept by `dump`; (b) the tree deleter and the sandbox
base live with the server and the options of each command take effect; (c) the scan precedes the
baseline. By reading only: a failed `save` leaves the in-memory cache held, as in Java
(`saveActionCache` reports the error and goes on); a different output base is a different server.

## Findings

### S1

None.

### S2

- **L-1. Execution is set up in builds where Java does not set it up.** `build --nobuild //:good`:
  Blaze writes `FilesystemValueChecker.getDirtyActionValues` (it checks the outputs); the oracle
  constructs the `ExecutionTool` and nothing else. `build //nopkg:zz` (fails in loading): Blaze
  writes the two `SpawnStrategyRegistry.<init>` records and the output check; the oracle writes
  neither (it never constructs the `ExecutionTool`). After `--nouse_action_cache`, `Loading
  action cache` comes before the strategy records, in the oracle after. The cause is declared
  (`execution_tool.rs:416`, the executor is created with the command's `SkyframeExecutor`), but
  java.log now shows it, against the ruling that java.log holds only records Bazel writes, and it
  is work (a stat of every output) a `--nobuild` should not do.
- **L-2. The asynchronous tree deleter has no pool.** `asynchronous_tree_deleter.rs:76-112`:
  after the rename the tree is deleted in the calling thread; `set_threads` only writes its
  record. Java deletes on one thread during a build and on `idle_threads` after it
  (`AsynchronousTreeDeleter.java:58-90`). The records are equal; the deletion is in the action's
  critical path. Declared in one doc line ("Blaze runs them at once"), not as a PORT note.
- **L-3. The held action cache is one process-wide slot** (`execution_tool.rs:918`), where Java has
  a field per `BlazeWorkspace`. `clear_persistent_action_cache` and `drop_persistent_action_cache`
  act on whatever is held, also another output base's; a get for another base replaces the slot.
  A server has one output base, so only a process with several runtimes (test fixtures) can see
  it. Also `save_action_cache` saves the build's own handle where Java saves the workspace's
  field (`BuildTool.java:682`); equal in every case of the session.

### S3, S4

- For the java.log owner, not this item: `FilesystemValueChecker` reports two more nodes scanned
  than the oracle in every build (635 against 633, 647 against 645).

# Item 3: step counting, the wiring

## What I checked

Read: `semantics.rs` 170-210 and the derive at :39, `eval.rs` 45-135 and the four call sites of
`configure_computation_steps`, `package_factory.rs` 250-345, 420-445,
`target_definition_context.rs` 880-956, `macro_class.rs` 448-504, `macro_function.rs` 270-300,
`package_function.rs` 825-890, 995-1025, `package_pieces.rs` 645-668, `skyframe_executor.rs`
355-382, `runtime.rs` 444-456, `package_metrics.rs` 405-432, `incremental.rs` 103-136; Java
`PackageFactory.java` 372-450, 536-552, `TargetDefinitionContext.java` 250-345,
`MacroClass.java` 450-470, `PackageFunction.java` 585-640, 1470-1500, `EvalMacroFunction.java`
195-215, `StarlarkRuleClassFunctions.java:1640`.

Not read: the interpreter patch (passed elsewhere), the rest of `package_pieces.rs` and of the
lazy-expansion port, `package_metrics.rs` beyond the record, the unit tests.

The accounting is Java's: the BUILD thread and every macro thread start from the context's count
and write it back when they stop (also on an error); the calling thread hands its count over
before an eagerly expanded symbolic macro and takes the context's count back after it, before the
result is examined; the limit of `PackageLimits` is plus one as in Java; the three checks
(`afterDoneLoadingPackage` twice, `afterDoneLoadingPackagePiece` twice) are at Java's call
sites with Java's texts, `MAX_COMPUTATION_STEPS_EXCEEDED` and persistent transience.

The claim about compiled code holds. Counting is compiled when an evaluator runs a file
(`eval.rs:94`), from the semantics of that evaluation; `StarlarkSemantics` derives equality over
all fields, `count_computation_steps` and `max_computation_steps` included, and the kept graph's
`LoadingSignature` holds the whole value (`incremental.rs:108-110`), so a change discards the
graph. With one process per command nothing compiled outlives the process: I found no
process-wide store of compiled modules (`git grep` of statics holding frozen modules: three: two
constants and the debugger's binding table), and the repository cache and the output base hold sources, not code. Probe: with one
process per command, a build without the flag and then the series with it give the oracle's
counts.

## The pairs

`build --nobuild --max_computation_steps=1 //<pkg>:all`; the count is the one the error states
("BUILD file computation took N steps, but --max_computation_steps=1", exit 1 on all sides).

| Program | Oracle | Blaze server | Blaze, one process |
|---|---|---|---|
| s1: seven BUILD-level statements (comprehensions, conditional, `exports_files`) | 95 | 95 | 95 |
| s2: legacy macro with a loop and a helper, called twice | 208 | 208 | 208 |
| s3: symbolic macro, called twice | 118 | 118 | 118 |
| s4: `select` in two attributes, concatenated | 34 | 34 | 34 |
| s5: `glob` with exclude and a subpackage, `subpackages` | 33 | 33 | 33 |
| s6: rule from a loaded .bzl with an initializer, two targets | 48 | 48 | 48 |
| s7: symbolic macro calling a nested one, a finalizer | 142 | 142 | 142 |
| s8: legacy macro calling symbolic macros around `existing_rules()` | 131 | 131 | 131 |
| s9: .bzl with top-level work, dict and string methods, a lambda | 112 | 112 | 112 |
| s10: one statement | 7 | 7 | 7 |
| s3, lazy expansion (`--experimental_lazy_macro_expansion_packages=*`) | 10 (piece text) | 10 | 10 |
| s7, lazy expansion | 13 (piece text) | 13 | 13 |
| s8, lazy expansion | 17, after an error | **81, no error** | **81, no error** |
| s2 with the limit 208 / 207 | builds / fails with 208 | equal | equal |
| `-k`, three packages | three errors, then the class line below | **class differs** | **class differs** |

Also equal: `info starlark-semantics --max_computation_steps=7`, and in server mode the three
java.log records "Packages with most computation steps" of the session, name by name and count by
count (ten entries, `@@platforms//cpu (162)` and the other external packages included).

## Findings

### S1

- **ST-1 (blocking). The limit's exception prints as the wrong Java class.**
  Input: `build --nobuild -k --max_computation_steps=1 //s10:all`. Oracle: `ERROR:
  com.google.devtools.build.lib.packages.PackageValidator$InvalidPackageException: no such package
  '@@bazel_tools//tools': BUILD file computation took 41 steps, but --max_computation_steps=1`.
  Blaze: `ERROR: com.google.devtools.build.lib.packages.NoSuchPackageException: no such package
  ...` (the rest equal). Rust: `InvalidPackageException` is a type alias of
  `NoSuchPackageException` (`package_validator.rs:12`), so `no_such_thing_java_class_name`
  (`blaze_analysis/src/toolchains/toolchain_exception.rs:175-180`) cannot tell them apart. Java:
  `PackageFactory.java:389` throws `InvalidPackageException` (`PackageValidator.java:28`). The
  same holds for every failure of a package validator.
- **ST-2 (blocking). Under lazy macro expansion `native.existing_rules()` outside a finalizer does
  not fail.** Input: package s8 (a legacy macro that calls `native.existing_rules()`), `build
  --nobuild --experimental_lazy_macro_expansion_packages=* //s8:all`. Oracle: "Error in
  existing_rules: under lazy macro expansion, existing_rules() is supported only in finalizer
  macros", the package is in error, exit 1. Blaze: "Build completed successfully", exit 0; with
  the limit it reports 81 steps where the oracle stops at 17. Java:
  `StarlarkNativeModule.java:519` (and `:447` for `existing_rule`); the text is nowhere in
  `crates/` and nothing marks the check as not ported. It belongs to the port of package pieces
  rather than to the counting; I found it through the counts and the item names that port.

### S2

- `count_computation_steps` is a Blaze-only field inside `StarlarkSemantics`, part of its
  equality and hash. I checked the two places that print or fingerprint semantics (`info
  starlark-semantics`; `semantics_fingerprint.rs` lists its fields); any other use of the whole
  value as a key sees a difference Java does not have. No case found.

### S3

- The loading listener is not told about package pieces, as in Java (its TODO). Nothing else.

### S4

- `package_factory.rs:254` says "Java has no piece validation yet" above a function that ports
  Java's step check for pieces; the sentence is about the validator only.

# Round 2 (at 5611029), item 3: step counting, the wiring

Reviewer: Fable 5.2, read-only. Commit 5611029 (code fd7fa73). Binary
`~/.cache/blaze/work/root-runs/blaze-5611029`, oracle 9.3.2, both as daemons, one workspace and
one output base per side; records in `~/.cache/blaze/work/review-steps-2/` (`probe.sh`,
`bazel-steps.txt`, `blaze-steps.txt`). Only the two findings and what the task named were read
again.

**Verdict: PASS.**

- **ST-1 fixed.** `NoSuchPackageKind::InvalidPackage` and `java_class_name` for the six kinds
  (`exceptions.rs:104-147`) match the five subclasses of `NoSuchPackageException` at the pin
  (`grep "extends NoSuchPackageException"`) and the class itself. Oracle and Blaze print the same
  line: `ERROR: ...PackageValidator$InvalidPackageException: no such package
  '@@bazel_tools//tools': BUILD file computation took 41 steps, ...`.
- **ST-2 fixed.** `starlark_native_module.rs:789-799` and `:823-833` are
  `StarlarkNativeModule.java:443-448` and `:515-520`: after the no-op check and
  `fromOrFailDisallowNonFinalizerMacros`, before the lookup, same texts.
- **Probe.** 20 commands, 130 lines of normalised output and exit codes: no difference. Among
  them: s8 rebuilt (a legacy macro calling two symbolic macros around `existing_rules()`) under
  lazy expansion: the error and exit 1, and with the limit "took 17 computation steps" on both
  sides (109 eagerly on both); `-k` with the limit, eager (class `InvalidPackageException`) and
  lazy (class `NoSuchPackageException`, the wrapped piece); the other kinds where the oracle
  prints a class: `--platforms=//nopkg:p` and `--platforms=@@nonexist//:p`
  (`BuildFileNotFoundException`); a package in error as platform, host platform, execution
  platform, toolchain and build setting (no class printed, texts equal); cquery; BEP `aborted`
  descriptions (two, equal).
- **Sweep, five sites:** `StarlarkNativeModule.java:115` (`allow_empty`), `:225` (key not found
  in view), `:556` (package group name), `:600`/`:604` (declared twice), `:665`
  (`package_relative_label`): each text is in `starlark_native_module.rs` at the commit.

Not done: `query` with the limit (my probe passed `--jobs` to query, an option error on both
sides; the fixer's record covers it); `RepositoryFetchException` and
`InvalidPackageNameException` were not provoked; the new unit tests were not read.

Round 1's S2 to S4 notes stand as they were (not blocking).
