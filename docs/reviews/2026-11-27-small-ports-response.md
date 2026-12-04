# Response to the review of 2026-11-27 (small ports), item 2 and D-1/D-2

Tree: `dafaec48` plus uncommitted changes (listed per item). Binary built from that tree
(`scripts/cargo-capped build -p blaze --bin blaze`, copied to
`~/.cache/blaze/work/sweep-2/bin/blaze`).

Probe: the reviewer's `probew.sh` and `wsw/` copied to `~/.cache/blaze/work/sweep-2/wasmrev/`
(paths changed, nothing else), with four more cases: `wat` (the text-format module `p.wat` saved
as `pwat.wasm`), `badver` (the magic followed by version 2), `zerot` (`timeout = 0`) and `dir`
(`hasattr`, `dir` and `type` of `repository_ctx`, with and without the flag). Outputs:
`wasmrev/wasm-oracle.txt` and `wasmrev/wasm-blaze.txt`.

`diff wasm-oracle.txt wasm-blaze.txt` now shows only these lines:

- `trap`, `badout`, `growneg`, `allocneg`: the engine's own trap and out-of-bounds texts (Chicory
  `Trapped on unreachable instruction` / `out of bounds memory access: attempted to access
  address: ...`, wasmi `wasm \`unreachable\` instruction executed` / `out of bounds memory
  access`), which the ruling of 2026-11-26 allows. `growneg` was a different failure before
  (instantiation refused); it is now the same out-of-bounds write as on the oracle.
- `currently loading: @@+repo+r_ok//`: a progress line that depends on timing.

## W-1 (S2): text-format modules

What changed:

- `Cargo.toml:19`: `wasmi = { version = "1.1.0", default-features = false, features = ["std"] }`.
  `Cargo.lock` no longer has `wat` among wasmi's dependencies.
- `crates/blaze_repo_rules/src/starlark/wasm.rs:329` `check_header`: Chicory's own magic and
  version checks run before the engine sees the bytes, with Chicory's text. `Parser.parse`
  rethrows a `MalformedException` with the prefix `section size mismatch, unexpected end of
  section or function, `; the magic check reports `magic header not detected, found: <4 bytes>
  expected: [0, 97, 115, 109]`, the version check `unknown binary version, found: <4 bytes>
  expected: [1, 0, 0, 0]`, a short file `length out of bounds` (`Encoding.readBytes`). Bytes
  print as Java's `Arrays.toString(byte[])` (signed). The texts were read from the Chicory
  classes in the oracle's `A-server.jar` (javap) and checked against the oracle.
- Unit test `header_errors_have_chicorys_text` (expectations from the oracle output below).

Probe, both sides the same:

```
#### bad
Error in load_wasm: section size mismatch, unexpected end of section or function, magic header not detected, found: [110, 111, 116, 32] expected: [0, 97, 115, 109]
#### wat
Error in load_wasm: section size mismatch, unexpected end of section or function, magic header not detected, found: [40, 109, 111, 100] expected: [0, 97, 115, 109]
#### badver
Error in load_wasm: section size mismatch, unexpected end of section or function, unknown binary version, found: [2, 0, 0, 0] expected: [1, 0, 0, 0]
```

## W-2 (S1): memory limits

What changed (`wasm.rs`):

- The module is kept as loaded (`WasmModuleData.module_content`). Each execution compiles it with
  memory 0's limits replaced by the computed `MemoryLimits(initialPages, maximumPages)`
  (`with_memory_limits`, `wasm.rs:884`, called at `wasm.rs:506`), as Chicory's
  `Instance.builder(wasmModule).withMemoryLimits(memLimits)` builds the memory from those limits
  and not from the module's. The store limiter is gone (the compiled module carries the
  maximum).
- Unit test `memory_limits_replace_the_modules_own`.

Probe, both sides the same:

```
max2: rc=1 out="" err=""
mem3: rc=3 out="" err=""
mem3lim1: rc=1 out="" err=""
mem3lim0: rc=1 out="" err=""
```

## W-3 (S2): signatures and export kinds

What changed (`wasm.rs`):

- `export` (`wasm.rs:614`): Chicory's `Instance.Exports.function` / `getExport`: `Unknown export
  with name <n>` for a missing export, `The export <n> is of type <GLOBAL|TABLE|MEMORY> and cannot
  be converted to FUNCTION` for another kind. Used for `_initialize`, `allocate_fn` and the
  function.
- `apply` (`wasm.rs:642`): calls untyped as Chicory does (`InterpreterMachine.call`,
  `StackFrame.<init>`): the locals are `Arrays.copyOf(args, ...)`, so missing arguments are zero
  and extra ones are dropped; the result is `null` for a function without results. wasmi itself
  checks a call's arguments, so `apply` builds the arguments of the callee's own type from the
  longs. A parameter or result of a type other than i32/i64 calls `unported!` (Chicory's long
  encoding of floats, vectors and references is not ported).
- A function without results: `execResult[0]` / `allocResult[0]` on null gives the
  NullPointerException's helpful message (`Cannot load from long array because "execResult" is
  null`), following the oracle's message style of W-7 (local variable names; not probed: no
  module in the probe has such a function).

Probe, both sides the same:

```
wrongsig: rc=3 out="" err=""
notfn: rc=-1 out="" err="Error executing notfn: The export notfn is of type GLOBAL and cannot be converted to FUNCTION"
allocate: rc=1051 out="" err=""
allocnotfn: rc=-1 out="" err="Error executing echo: The export notfn is of type GLOBAL and cannot be converted to FUNCTION"
allocwrongsig: rc=3 out="\x03\x00\x00" err=""
```

## W-4 (S2): zero or negative timeout

What changed:

- `base_external_context.rs:2979`: the timeout in milliseconds (`Math.round(timeoutSeconds *
  1000L * timeoutScaling)`) is passed as is, no longer raised to zero.
- `wasm.rs:455`: a timeout of zero or less times out at once, as `invokeAny(..., timeoutMillis,
  MILLISECONDS)` throws `TimeoutException` when it has no time to wait.

Probe, both sides the same:

```
negt: rc=-1 out="" err="Error executing echo: timed out"
zerot: rc=-1 out="" err="Error executing echo: timed out"
```

## W-5 (S2): the methods exist only with the flag

What changed:

- `base_external_context.rs:2891` `wasm_methods`: `load_wasm` and `execute_wasm` moved out of
  `base_external_context_methods`; the call-time flag checks and `no_such_method` are removed.
- `context.rs:227` `RepositoryCtxWithWasm` and `context.rs:330` `ModuleCtxWithWasm`: the context
  types with the two methods (same `type`, `repr`, fields and other methods). starlark-rust's
  method table is per type and cannot depend on the thread's semantics, so the flag picks the
  type when the context is allocated (`alloc_repository_ctx`, `context.rs:252`, used at
  `repository_fetch_function.rs:1054`; `alloc_module_ctx`, `context.rs:366`, used at
  `runnable_extension.rs:521`). Methods that took `&RepositoryCtx` / `&ModuleCtx` now take the
  value and use `repository_ctx_of` / `module_ctx_of`.

Probe, both sides the same:

```
#### dir (flag on)
dir: True True True repository_ctx
#### flagoff-dir
dir: False False False repository_ctx
#### flagoff
ERROR: .../wsw/repo.bzl:42:12: An error occurred during the fetch of repository '+repo+r_tmo':
Error: 'repository_ctx' value has no field or method 'execute_wasm'
```

Not probed: `module_ctx` (same mechanism).

## W-7 (S4), done with W-3

`wasm.rs:551`: a module without a memory fails at `memory.write` with the oracle's text. Probe,
both sides the same:

```
nomem: rc=-1 out="" err="Error executing f: Cannot invoke \"com.dylibso.chicory.runtime.Memory.write(int, byte[])\" because \"memory\" is null"
```

## W-6 (S3): done (round 2)

- The workspace rules log is ported: `crates/blaze_repo_rules/src/workspace_rule_event.rs`
  (`WorkspaceRuleEvent` and its 16 factories), the events posted at all 16 call sites of
  `repository_ctx` / `module_ctx` (`base_external_context.rs`, `repository_context.rs`; the
  `os` field through the thread's listener, `thread.rs` `post`), the proto
  (`crates/blaze_protos/proto/.../bazel/debug/workspace_log.proto`), and `WorkspaceRuleModule`
  (`crates/blaze_runtime/src/bazel_modules.rs`: opens the log in `beforeCommand`, writes each
  event, closes in `afterCommand`, with Java's two failure codes).
- Profiler: `WASM_LOAD` ("load <path>", "parse") and `WASM_EXEC` ("execute <fn>",
  "initialize", "copy input", "execute", "copy output") spans in `wasm.rs`.
- Interrupt: the call's fuel loop looks at the command thread's interrupt with the deadline and
  ends with Java's `InterruptedException` (`ExecuteError::Interrupted`, the evaluation aborts as
  interrupted).

Probe (`~/.cache/blaze/work/sweep-2/wl-probe.sh`, one repository rule calling file, read,
which, execute, os, symlink, template, delete, rename, patch, extract, a `file://` download,
download_and_extract, load_wasm and execute_wasm, with
`--experimental_workspace_rules_log_file`): the two logs have the same 17 events field by field
(decoded with `wl-decode.py`); the only difference is the value of the environment variable `_`
(the client binary's path) inside the execute event. A log path in a missing directory gives the
same two errors (`/nonexistent/dir/x.log (No such file or directory)`, `Error initializing
workspace rule log file.`) and exit code 2 on both sides.

Not probed: the profiler spans and the interrupt (no oracle comparison).

## D-1 (S2): fast digest I/O error

`crates/blaze_repo_fetch/src/cache/download_cache.rs:425`: the I/O error of
`path.getFastDigest()` propagates (as `IOException` in Java) instead of falling back to reading
the file. Not probed (needs a file system whose fast digest fails).

## D-2 (S4): stale comment

`crates/blaze_runtime/src/bazel_modules.rs:393`: the comment now says the Unix file system uses
the hash function of `--digest_function` and `--unix_digest_hash_attribute_name`.

## E-1 (S3): done (round 2)

Every native rule's computed default records its Java class name, and no native late-bound
default is of the `Other` kind, so the two `unported!` calls in `attribute_info_extractor.rs`
are no longer reached by a native rule (their messages now say so).
`RuleInfoExtractorTest.allNativeRulesAreSupported` is no longer ignored and passes. Probe
(`e1-probe.sh`: `starlark_doc_extract` of symbolic macros inheriting the attributes of
`native.genrule`, `native.config_setting` and `native.filegroup`): the textproto (481 lines) is
equal on both sides.

## Tests

`scripts/cargo-capped test -p blaze_repo_rules -p blaze_repo_fetch`: 307 passed, 1 failed,
8 ignored. The failure is `oracle_extraction_test::platforms_tarball_from_shared_cache_matches_oracle_extraction`:
it compares a `platforms` tarball from the shared repository cache with an oracle extraction that
now holds a newer `platforms` (different `BUILD` contents and mtimes). It does not touch the
changed code; the test's inputs changed under it.

# java.log, review of checkpoints 48-49

Response to `docs/reviews/2026-12-02-small-ports-49.md`, item 4 (server-mode java.log).

- L-1: the per-command `BlazeCommandDispatcher.releaseBuildArena` record is removed. The warning
  for a build-arena lease still held after a command is not a java.log record either (root's
  ruling 2026-12-03: java.log holds only records Bazel writes); it goes to the server's own
  stderr (`crates/blaze_runtime/src/dispatcher.rs`, `release_build_arena`).
- L-2: `grpc-command-%d` names follow Java's cached pool (`GrpcServerImpl.java:362-368`): an idle
  name is reused (the last one to go idle first), a name idle for 60 s is dropped, otherwise the
  next number (`CommandExecutorPoolNames`, `crates/blaze_server/src/grpc_server_impl.rs`, tests
  `command_executor_pool_names_tests`). Each task still runs on a fresh OS thread.
- L-3: records ported at their Java sites: `BlazeCommandDispatcher.exec` "Exit status was",
  `AbstractParallelEvaluator$Evaluate.run` "Aborting evaluation while evaluating",
  `DiffAwarenessManager` (3), `SkyframeExecutor.logDiffInfo`, `FilesystemValueChecker` (4),
  `ExternalFilesHelper.maybeHandleExternalFile`, `InvalidatingNodeVisitor.run`,
  `ExtremaPackageMetricsRecorder.logIfNonEmpty` (6), `VirtualCgroup` (4). The rest of the
  oracle-only records are being ported (list in the implementer's report).
- S4, publish without an open log and with a rotate limit: ported (Java's NullPointerException,
  then Flogger's `handleError` and "logging error: ..." on stderr; test
  `publish_of_an_unopenable_log_with_a_rotate_limit_throws` in
  `crates/blaze_runtime/src/server_log.rs`).

Declared deviations (root's ruling 2026-12-03):

- Thread numbers. A record's thread field is the OS thread id; Java's is the JVM's thread number
  (`Thread.threadId()`). Not ported: Blaze has no JVM, and the oracle's numbers are not
  reproducible between runs of the same session (the first gRPC worker was 43 in two oracle runs
  and 44 in two others; `grpc-command-0` 44 or 45).
- Garbage-collector records. `PostGCMemoryUseRecorder` ("Listening for notifications from GC:
  ...", `handleNotification`) and the figures of `GcAndInternerShrinkingIdleTask` describe the
  JVM's collector; Blaze has none, so the first are not written and the second carry Blaze's own
  memory figures.
- Order of `ModuleActionContextRegistry.logActionContexts`. Java logs its
  `MutableClassToInstanceMap` (a `HashMap` keyed by `Class` objects), so the order of the
  `IdentifyingTypeToContext` records follows the classes' identity hash codes and changes from one
  server to the next. Two oracle servers that ran the same five-command session (build, failing
  build, query, info, clean) on 2026-12-03 began with `TestActionContext,
  SymlinkTreeActionContext, TemplateExpansionContext, CppIncludeExtractionContext`
  (`~/.cache/blaze/work/server-5/bazel-root/62067b0147348ffe6b753e4be3c6df99/java.log.fedora.liamwarfield.log.java.20261203-121251.574859`)
  and with `TestActionContext, SwigIncludeScanningContext, SpawnStrategyRegistry,
  SpawnStrategyResolver` (`…java.log.fedora.liamwarfield.log.java.20261203-121307.579270`). Blaze
  logs the records in Java's registration order, each identifying type once with its last
  registration (`crates/blaze_sky_exec/src/skyframe_action_executor.rs`,
  `ActionContexts::log_action_contexts`).

# Computation steps (patch 0074 wiring), root's ruling 2026-12-03

- Java's `StarlarkThread` always counts steps. Blaze compiles them in every command of a server
  (`BlazeRuntime.serverMain` sets `blaze_starlark::semantics::set_count_computation_steps_by_default`),
  so the default "Packages with most computation steps" java.log record shows Java's figures; a
  process that runs one command (in-process server, `--batch`) counts only with
  `--max_computation_steps` or package-metrics options other than the defaults.
- Cost, measured with `scripts/steps-cost` (release binary of tree 3cea6739 plus uncommitted work
  at 15:35, a fresh server per run, `build --nobuild //:re2`, three runs each): counting off 8.58,
  8.79, 8.95 s (mean 8.77 s); counting on 9.50, 9.00, 9.23 s (mean 9.24 s): about +5%.
