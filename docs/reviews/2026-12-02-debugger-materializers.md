# Review: Starlark debugger and materializers (first review)

Date 2026-12-02. Reviewer (Fable 5.2, read-only). Commit under review: `bdc0ea3` (code of
checkpoint 47, `4ab1357` + `49b5618`). Blaze binary probed: `~/.cache/blaze/work/root-runs/blaze-49b5618`.
None of the reviewed files had moved in the working tree against `bdc0ea3`
(`git diff --stat` empty for each), so line numbers below are valid for the commit.

## Verdicts

- **Debugger: STOP** at `bdc0ea3`. Blocking: D-1, D-2, D-3, D-4, D-5.
- **Materializers: PASS** at `bdc0ea3`, with open items M-1 to M-4 (none blocks).

## Scope

Read (Rust against the pinned Java):

- `blaze_starlark/src/debug.rs` against `net/starlark/java/eval/Debug.java`, `Eval.exec`
  (Eval.java:287-292), `StarlarkThread.Frame`.
- `blaze_starlarkdebug/src/{thread_handler,server,serialization}.rs`, the frame and scope part of
  `event_helper.rs`, against `ThreadHandler`, `StarlarkDebugServer`, `DebuggerSerialization`,
  `ThreadObjectMap`, `DebugEventHelper`.
- The interpreter's statement hook: `third_party/starlark-rust/starlark/src/eval/bc/compiler/stmt.rs`,
  `eval/compiler/stmt.rs` (what is compiled away), `eval/compiler/module.rs` (`load`),
  `debug/evaluate.rs`, `debug/inspect.rs`. The debugger adds no interpreter patch (it uses the
  upstream `before_stmt_for_dap`, `eval_statements`, `local_variables_at_frame`, plus
  `java_globals`/`java_get_global` of patch 0057); that matches the ruling of 2026-11-26.
- Materializers: `dormant_dependency.rs`, `providers/materialized_deps_info.rs`,
  `starlark/starlark_materializer.rs`, the materializer parts of
  `producers/dependency_map_producer.rs` (lines 292-420, 560-720, 1228-1340), against
  `DormantDependency`, `MaterializedDepsInfo`, `MaterializedDepsInfoApi`,
  `StarlarkAttrModule.StarlarkMaterializer`, `DependencyMapProducer`,
  `DependencyProducer.evaluateMaterializerTargets`, `RuleContext.Builder` (materializer targets).
- Tests: counts and expected strings of the three materializer test classes against the Java.

Probe (oracle against Blaze, one workspace and one output base per side, servers shut down):
`~/.cache/blaze/work/review-debugger/` holds `ws/`, `probe.py` (it drives
`scripts/starlark-debug/client`'s session class), `oracle.txt`, `blaze.txt`, `blaze-2.txt` and the
stderr files. I deleted the four output roots I created there.

Not read: `transport.rs`, the event constructors at the top of `event_helper.rs`,
`StarlarkDebuggerModule` in `bazel_modules.rs` (graph discard on flag change), the hook install
sites in `eval.rs`, `blaze_analysis` and `blaze_bzlmod`, the two debugger test files line by line,
`starlark_attributes_collection.rs` (dormant values in `ctx.attr`), `attr_module.rs`,
`computed_default.rs`, the test fixture `analysis_common`. No probe of pause-thread requests,
`PauseThread` id 0, client disconnect in mid-pause, OVER/OUT beyond the implementer's transcript,
aspects, or cquery on materializers. Thread races were reviewed by reading only.

## Debugger findings

Probe input (`ws/pkg/defs.bzl`; BUILD is `load(":defs.bzl", "helper")` / `x = helper("a")` /
`filegroup(name = "t")`):

```
 1 """Module doc."""
 2 load(":other.bzl", "K")
 4 def helper(name):
 5     """Doc."""
 6     pass
 7     d = {"a": 1}
 8     s = depset(["x"], transitive = [depset(["y"])])
 9     st = struct(f = len, g = 2)
10     return sorted([2, 1], key = keyfn)
12 def keyfn(v):
13     return v
```

Breakpoints: BUILD:1, defs.bzl:1, 2, 5, 6, 7 (condition `1 // 0`), 10.

### S1

**D-1. ListFrames panics the interpreter and fails the build when a built-in frame is on the
stack.** Paused in `keyfn` (called by `sorted`), `ListFrames` answers
`Thread N is not paused or does not exist.`; the build then ends with
`ERROR: Error: internal error: Starlark evaluation panicked: assertion failed: slot.0 < self.frame().local_count`
and exit code 1 (`blaze.txt`, `blaze-2.txt`; the second run rules out the `y = 3` evaluation).
The oracle answers four frames (`keyfn`, `sorted at <builtin>:0:0` with an empty global scope,
`helper at defs.bzl:10:18`, `<toplevel>`) and the build exits 0.
Rust: `thread_handler.rs:438-448` (`local_variables_at_frame(i)` for every frame, index taken
from `debug.rs:358-392`, which gives a built-in frame a locals index and no location).
Java: `ThreadHandler.java:239`, `DebugEventHelper.java:144` (module variables only for a
`StarlarkFunction`), `StarlarkThread.java:295` (`fr.loc = fn.getLocation()`, `<builtin>`).
Fix: a built-in frame gets location `<builtin>:0:0`, no locals and an empty global scope; no
request may panic the evaluation thread (and a panic there must not leave the thread in
`paused_threads`).

**D-2. Statements the interpreter compiles to nothing never pause.** Java calls the debugger
before every statement (`Eval.java:287-292`). In Blaze a breakpoint never hits on a `load` line
(BUILD:1, defs.bzl:2; `eval/compiler/module.rs:173` runs `load` outside the bytecode), on a
function's docstring or any other pure expression statement (defs.bzl:5;
`eval/compiler/stmt.rs:266`), or on `pass` (defs.bzl:6; `stmt.rs:879`). The oracle pauses at all
four (`oracle.txt` lines 6-18). The same lines are skipped by stepping: INTO a documented
function pauses at the docstring line in Java and at the next statement in Blaze, and a thread in
state INITIALIZING reports a different first location when its file starts with `load`.
A statement under a constant condition (`if True:` folds, `stmt.rs:307`) is the same class; not
probed.
On the `pass` question: yes, it is observable and it blocks. `pass` is a `FlowStatement`, so
`Eval.exec` sets the frame location and calls `dbg.before`; the client receives `ThreadPaused
HIT_BREAKPOINT` (or `STEPPING`) and the thread waits on its semaphore until resumed. The notes
under-report this: it is not `pass` alone, and `load` and docstrings are on nearly every file.
Rust: `debug.rs:95-131` can only forward what the hook reports.
Fix: needs the interpreter to report these statements (a patch that emits a statement mark for
`pass`, `load` and dropped expression statements when instrumentation is on, listed in
PATCHES.md). The ruling of 2026-11-26 chose the existing hook without knowing this; it needs a
new ruling by the user, not a note.

**D-3. Children of a depset are wrong.** Blaze: one child, `to_list: builtin_function_or_method`.
Oracle: `order: string = default`, `directs: List = ["y", "x"] +children`,
`transitives: List = []`. Java: `Depset.java:331 getDebugAttributes`,
`DebuggerSerialization.java:98`. Rust: `serialization.rs:138` has no
`ValueWithDebugAttributes` case, and `blaze_starlark/src/depset.rs:788` marks it
`PORT: skipped, debugger-only (no Starlark debugger in Blaze)`, which is now false and silent.
`DebuggerSerializationTest.testSimpleNestedSet` and `testNestedSetWithNestedChildren` cover it
and are not ported (D-6). Fix: port `getDebugAttributes` (type `List` for the two Java lists).

**D-4. A dict entry is rendered with guessed strings.** Blaze: `[0]: Entry = <unknown object
java.util.LinkedHashMap$Entry>`. Oracle: `[0]: UnmodifiableEntry = "a": 1`. Rust:
`serialization.rs:46`, `:76`, `:88`. Java: `Dict.java:721` (entries of
`Collections.unmodifiableMap`), `Starlark.type`, `Printer.repr` (prints a `Map.Entry` as
`key: value`). Both values were guessed, not taken from the Java or the oracle.

**D-5. Evaluation errors carry a wrong traceback.** Condition `1 // 0` at defs.bzl:7, and
`Evaluate "1 // 0"`: Blaze prints `File "<builtin>", in helper` and
`File "<debug eval>", line 1, column 3, in None`; the oracle prints
`File "<WS>/pkg/defs.bzl", line 7, column 5, in helper` with its source line and
`... in <toplevel>`. Rust: `thread_handler.rs:549-578` (`eval_statements` pushes a frame with
no function and the paused frame has no recorded location). Java: `ThreadHandler.java:300, 401`
(`getMessageWithStack`), `Eval.java:291` (the paused frame's location is the statement).

**D-7. A struct field holding a built-in function is dropped.** `struct(f = len, g = 2)`: Blaze
lists `g` only, the oracle `f` and `g`. Rust: `serialization.rs:202` filters by type name to
drop `to_json`/`to_proto`; Java uses `Structure.getFieldNames()`
(`DebuggerSerialization.java:111`). Not blocking alone; fix with D-3 and D-4.

### S2

**D-6. Two Java test classes of ported classes are missing without a marker:**
`DebuggerSerializationTest` (11 tests) and `DebugServerTransportTest`. The notes do not mention
them. D-3, D-4 and D-7 would have failed there. Port them (ignored with a reason where not yet
possible).

**D-8. `evaluate` reads frame locals after resolving against globals** (declared in the notes).
Besides the declared shadowing case, an assignment differs: the oracle's `Evaluate "y = 3"`
binds a module global that later `ListFrames` show (`y: int = 3` in `oracle.txt`); Blaze's
`eval_statements` puts locals and frozen names into the live module and takes them out again.
Blaze's side was not observed because of D-1. Check after D-1 is fixed.

**D-9. An unknown stepping value resumes the thread.** `server.rs:218`
`unwrap_or(SteppingProto::None)`; Java `DebugEventHelper.java:172-185` throws
`IllegalArgumentException("Unsupported stepping type")`, which kills the listener thread
(`Debug server listener thread died: ...`) and closes the server.

**D-10. `on_close` runs when closing the transport failed.** `server.rs:131`; Java
`StarlarkDebugServer.java:131-144` skips `callback.onClose()` on an `IOException`.

**D-11. Oracle evidence is one happy-path scenario** (`scripts/starlark-debug/e2e`): no `load`,
docstring, `pass`, dict, depset, struct, built-in frame or runtime error in it. Extend it with
the probe's cases once fixed.

### Read and found equal

Pause decision order, stepping predicates (`Debug.stepControl`), `pauseThread` and `resumeThread`
error texts, `resumeAllThreads`, lock order (no cycle), server request dispatch and
`PAYLOAD_NOT_SET` text, shutdown resuming all paused threads. The channel design (the paused
thread answers the requests) keeps Java's order of events and responses. The window between the
`is_closed` check and registering the pause exists in Java too.

### S3

- `test_analysis_reset_with_breakpoint_deletes_skyframe_file_node` ignored (no invalidation
  event in the graph listener).
- Two server tests ignored for `pass`; they belong to D-2.

### S4

`let _ = i;` in `dependency_map_producer.rs:394` is dead.

## Materializer findings

No S1 found. The materializer step (`getMaterializationResultMaybe`, `createMaterializerMap`,
`computePrerequisitesForMaterializer`, error event then `MaterializerException` text, the empty
result, the flattening in label order), the materializer-rule expansion (alias exemption, nested
materializer error, label-list check, both texts, order of appended values) and the conversion
of the materializer's result (`Expected a single dormant dependency or None`, `Sequence.cast`)
follow the Java. The 70 Java tests are all present (28, 27, 15; none ignored) and every expected
event string of the Java tests appears verbatim in the Rust tests (56 strings checked by script).
I did not run them.

### S2

**M-1. `MaterializedDepsInfo(deps = range(0))` is rejected.** `materialized_deps_info.rs:134-146`
accepts list and tuple only; Java's parameter is `Sequence` (a `range` is one), so an empty range
gives an empty provider. Masked: no rule writes this.

**M-2. No oracle evidence.** Acceptance is the Java tests only, on a fixture that adds the
allowlist to a mirror of `@bazel_tools`. What cquery prints for a materializer target or a
materialized edge, and what an aspect sees, is not compared with the oracle and I did not probe
it (the real tools lack `materializer_rule_allowlist`).

**M-3. The materializer runs again after a Skyframe restart** in the second step
(`dependency_map_producer.rs:1339` returns "missing"; the first step's guard at `:303-310` only
covers the first pass). Java keeps the state machine and calls it once. Observable only if a
`print` in a materializer survives a restarted evaluation; not probed.

### S3

**M-4.** `MaterializedDepsInfo.deps` read from Starlark and its repr call `unported!`
(`materialized_deps_info.rs:74, 85`). Reachable from `cquery --output=starlark` with
`providers(target)` on a materializer target.

## What a re-check needs

D-1, D-3, D-4, D-5 (and D-7) fixed with the probe's transcript equal to `oracle.txt` for those
parts; D-6 ported; for D-2 either the interpreter reports the missing statements, or the user
rules that the gap stays, in `docs/decisions.md`.
