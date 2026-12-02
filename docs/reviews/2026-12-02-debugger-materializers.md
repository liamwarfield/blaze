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

# Round 2 (debugger, at a3071cd)

Date 2026-12-02. Reviewer (Fable 5.2, read-only). Commit: `a3071cd` (code `db05062`), read with
`git show a3071cd:<path>` where the tree had moved. Binary: `~/.cache/blaze/work/root-runs/blaze-a3071cd`.

**Verdict: STOP at `a3071cd`.** Blocking: R2-1, R2-2, R2-3 (three new S1, found by the probe in
the code of patches 0070 and 0071 and the frame listing). D-1 to D-5 are closed.

## What I checked

- Read: the diff `0e909d4..a3071cd` of `third_party/starlark-rust` (patches 0070-0072, all of
  it), `eval/compiler/stmt.rs` and `def.rs::function_body` at the commit, the lambda case of
  `expr.rs`, `blaze_starlark/src/debug.rs` (hook, frames, `check_statement`),
  `thread_handler.rs:420-760` (frames, globals, evaluate, traceback), the diff of `server.rs`.
  Java: `Eval.exec` and `execFor` (Eval.java:130-160, 287-323), `StarlarkThread.Frame.getLocals`
  (:203-232), `Resolver` (lambda body :848, load binding :1170), `ReturnStatement.make` (:34),
  `Module.ofInnermostEnclosingStarlarkFunction` (:121), `ThreadHandler.doEvaluate` (:307-320).
- Probe (my own; not the fixer's scenario): `~/.cache/blaze/work/review-debugger-2/` holds `ws/`,
  `probe.py`, `client.py` (the client of the commit), `oracle.txt`, `blaze.txt` (482 and 485
  lines) and the stderr files. One workspace, one output base per side, `--jobs=4`,
  `--max_idle_secs=60`, `shutdown` after each side, run while `root-suite-5f68157` was
  inactive; the four output roots are deleted. Breakpoints at `defs.bzl:1`, `BUILD:1`,
  `defs.bzl:7` (condition `1 // 0`) and in a rule implementation; every pause in `pkg/` is
  resumed with INTO, so the transcript is the statement-by-statement trace: module docstring,
  `load`, `def`, function docstring, `pass`, `if True`/`elif`/`else`, a taken `elif`, `for` over
  `[]`, a `for` with `continue` and `break`, a multi-line lambda, `a; b` on one line, a nested
  `def` with a captured variable, a comprehension, `sorted(key = f)`, a one-expression function,
  a rule implementation (a thread with no top-level frame). Frames are listed at eight places;
  13 statements are evaluated in `helper`, more in `keyfn`, `f2`, `_impl` and at both top levels.
- Result: 41 pauses on each side, the same sequence, reasons and locations except R2-1. Every
  other difference of the two transcripts is listed below. Build exit code 0 on both sides;
  stderr equal except progress lines.

Not read: `def_inline.rs` (what upstream inlines), the bytecode loop that fires the marks
(`evaluator.rs:1284`, round 1 found it unchanged), the nine install sites of the hook and whether
every Java `StarlarkThread` has one (probed: `.bzl` top level, BUILD, macro call, rule
implementation; not probed: aspects, repository rules, module extensions, MODULE.bazel,
transitions, builtins `.bzl`), `serialization.rs`, `depset.rs`, `transport.rs`, the three new test
files line by line, the conformance tests of the patches. No probe of OVER/OUT, pause requests,
an unknown stepping value, or a failing close.

## D-1 to D-5

- D-1 closed: `keyfn` under `sorted` lists 4 frames, `sorted at <builtin>:0:0` with no scopes,
  equal; no panic; a traceback through the built-in frame is equal.
- D-2 closed for every statement kind in the probe (list above); see R2-1 for the lambda body.
- D-3 closed: `order`, `directs: List`, `transitives: List` equal.
- D-4 closed: `[0]: UnmodifiableEntry = "a": 1`, children `key`, `value` equal.
- D-5 closed: the condition error at `defs.bzl:7` (`CONDITIONAL_BREAKPOINT_ERROR`) and five
  evaluate tracebacks (function, built-in between, `.bzl` top level) equal.
- D-6: both test classes are in the commit (11 serialization tests, 2 ignored with a reason; 2
  transport tests); not read line by line.
- D-7 closed: `f: builtin_function_or_method = <built-in function len>` and `g`, equal.
- D-8 closed for one thread (see 0072 below); across threads it is leftover K-1.
- D-9: `server.rs` passes the unknown value on and ends the listener with Java's first line;
  read, not probed.
- D-10: `on_close` only after a successful close; read, not probed.
- D-11: the scenario exists; my probe is independent of it and agrees on its cases.

## The three interpreter patches

**0070.** Java announces every statement `Eval.exec` runs (Eval.java:287-292): all ten kinds,
the statements of `if`, `for` and function bodies each time they run, at
`Statement.getStartLocation()`. Comprehension clauses are not statements and are not announced
(Eval.java:878); a lambda body is one (a synthesized `return`). The patch marks in
`Compiler::stmt`, which every nested statement passes (`stmt_if`, `stmt_if_else`, `For`,
`Statements`, `function_body`), so marks survive constant folding and are dropped only with code
that Java does not run either (after `return`, the untaken constant branch, the body of a `for`
over an empty literal). The probe's trace is equal on all of it, once per statement. One
location is wrong: R2-1.
With no hook: `stmt()` returns what it returned (the patch only restructures the tail),
`write_bc` marks as before (`!java_statements` is true), `load` takes no new branch, no
`DebugMark` is ever made. I found no branch taken without the hook. The new enum variants
(`StmtCompiled::DebugMark` in the middle, opcode before `End`) change no behaviour (S4: a
`StarlarkPagable` enum got a variant in the middle; harmless unless compiled statements are
stored across binaries).
Inlining off: with the hook a one-expression function pushes a frame where upstream would
inline it. That is Java's behaviour (the probe pauses in `f2` with frame `f2`, as the oracle).
It can change observable behaviour only against the same build without the debugger: call-stack
depth (starlark-rust's stack limit) and frames in a traceback through such a function. I did not
read `def_inline.rs`, so I cannot say whether the inlined form drops a traceback frame without
the debugger; that would be a finding against the flag-off interpreter, not against this patch.

**0071.** Against `Debug.getCallStack`/`Frame.getLocals`: native entries get no locals and the
slot frames are matched with `def`/`lambda` entries only; the walk is right for
`def -> native -> def` (probe) and for a function called from Rust (no top-level frame, probe
`_impl`). Cells are read through. Two deviations: R2-2 (free variables listed as locals) and
leftover K-2.

**0072.** Java runs the statement with `Starlark.execFile(input, FileOptions.DEFAULT, module,
thread)` in the module of the innermost Starlark function (ThreadHandler.java:307-320). Visible:
that module's globals, predeclared and universal names. Not visible: the frame's locals,
parameters, captured variables, and names a `.bzl` binds with `load`. The oracle confirms it:
`name`, `q`, `v`, `ctx`, `K` all give `name '…' is not defined`. So the fixer's "locals are not
visible" is what Java does at the pin. An assignment becomes a global of that module, for every
thread (the oracle shows `y` and `g` in `_impl`'s global scope on the analysis thread).
`FileOptions.DEFAULT` rules apply (`for` at top level and a rebinding in one statement are
errors, equal). The patch does this for the evaluator that ran the statement; the restore of the
executing module (names removed from the end, all slots put back) reads right. Deviation:
leftover K-1.

## Findings

### S1 (blocking)

**R2-1. A lambda body is announced at the `lambda` keyword, not at the body.** Input
(`defs.bzl:26-27`, then `f(1)`):
```
    f = lambda v: (
        v)
```
Oracle: `STEPPING at defs.bzl:27:9`, frame `lambda at defs.bzl:27:9`. Blaze: `26:9` for both. A
breakpoint on line 27 never hits in Blaze, and one on line 26 hits a second time inside the call;
for a one-line lambda the column is wrong. Java: `Resolver.java:848`
(`ReturnStatement.make(expr.getBody())`), `ReturnStatement.java:35` (start offset is the body's),
`Eval.java:290`. Rust: `third_party/starlark-rust/starlark/src/eval/compiler/expr.rs:1238-1243`
(the synthesized `return` gets the whole lambda's span), marked by `eval/compiler/stmt.rs:728`.
The mark of a lambda's body must be at the body expression; the span used for errors need not
change.

**R2-2. A nested function's captured variables are listed as its locals.** Input: `def inner(z):
return z + q` inside `helper` (`q` is `helper`'s). Paused at `defs.bzl:30`, frame `inner`:
oracle `z: int = 1`; Blaze `z: int = 1`, `q: int = 5`. Java: `StarlarkThread.java:203-232`
(`getLocals` walks `rfn.getLocals()`; free variables are in `fn.getFreeVar`, Eval.java:206-212,
808, and are not locals). Rust: `third_party/starlark-rust/starlark/src/debug/inspect.rs:75`
(patch 0071 lists every named slot of the frame, the slots holding the parent's cells included).

**R2-3. The top-level frame of a `.bzl` file has no local scope.** Input: `defs.bzl` line 2
`load(":other.bzl", "K")`, paused at `defs.bzl:37:1`. Oracle: `frame <toplevel>` with `scope
local` / `K: int = 1`, then the global scope. Blaze: the global scope only. Java:
`Resolver.java:1170` (a `load` binding of a file whose loads do not bind globally is a local of
the top-level function), `StarlarkThread.java:203`, `DebugEventHelper.java:144`. Rust:
`crates/blaze_starlarkdebug/src/thread_handler.rs:494-502` (`TopLevel` gets `Vec::new()`; the
comment "comprehension bindings only" is wrong for a `.bzl`). The names are already known
(`debug::load_bound_of_file`) and are rightly kept out of the globals and of evaluation. Every
pause at the top level of a `.bzl` with a `load`, and every stack whose bottom is one, shows it.

### S1 (not blocking the debugger; belongs to the Java front-end port)

**R2-4. Error count of a syntax error.** `Evaluate "y +"`: oracle `syntax error at 'newline':
expected expression (+ 1 more)`, Blaze without `(+ 1 more)`. `debug.rs::check_statement` formats
right (`z = 1\nz = 2` gives `'z' redeclared at top level (+ 1 more)` on both sides); the parser
port (`blaze_starlark::syntax::java::parse_file`) reports one error where Java's reports two.

### Known leftovers (ruling of 2026-12-02 in docs/decisions.md; not blocking)

- K-1, a global bound in another file's frozen module: confirmed. After `y = 4` and `def g()…`
  evaluated in `helper`, the oracle's `_impl` frame on the analysis thread lists `y` and `g` and
  `Evaluate y` gives 4; Blaze gives `name 'y' is not defined`. Same cause: such a function prints
  as `<function g>`, Java `<function g from //pkg:defs.bzl>` (5 places in the transcript).
- K-2, comprehension variables in locals: confirmed, and it shows in an ordinary session (`e:
  int = 3` in `helper`'s locals after `w = [e for e in [3] if e]`, 5 listings). The re-check
  covers it (patch 0073 is in the working tree, not in this commit).
- K-3, a float in a NestedSet description; K-4, one ignored integration test; the JVM stack
  trace of two server messages (declared deviation): not probed.

### S3, S4

- S3: `test_simple_array`, `test_nested_array` ignored with a reason (no Java array in Blaze).
- S4: see 0070 (enum variant in the middle of a pagable enum).

## What a re-check needs

R2-1 to R2-3 fixed, with `probe.py` of `review-debugger-2` giving transcripts equal to
`oracle.txt` except K-1 (or equal there too once it is fixed). The fixer's e2e scenario should
gain a multi-line lambda, a nested `def` with a captured variable, a frame listing at a `.bzl`
top level after a `load`, and a rule implementation.
