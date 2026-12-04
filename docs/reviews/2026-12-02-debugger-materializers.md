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

# Round 3 (debugger, at ebfc600)

Date 2026-12-03. Reviewer (Fable 5.2, read-only, no Cargo). Commit `ebfc600` (code `6b60537`),
read with `git show ebfc600:<path>`. Binary `~/.cache/blaze/work/root-runs/blaze-ebfc600`.

**Verdicts.** Debugger: **STOP at `ebfc600`**, blocking R3-1 (patch 0073). R2-1 to R2-4 are
closed. Patch 0074 alone: **PASS at `ebfc600`**, by reading and against the oracle's counts; the
Blaze side could not be run (see there).

## What I did

- Round-2 probe again (`probe.py` and `client.py` of `review-debugger-2`, copied; binary and
  directory changed only), Blaze side, against round 2's `oracle.txt`.
- Probe 2 (mine, both sides): `pkg2/defs.bzl`, a breakpoint in `callee`, frames listed at each
  pause: a call whose callee expression is a comprehension, a call inside a comprehension, a
  call after a dict comprehension.
- Step counts: ten programs of mine (`ws/p1` to `p10`), the oracle's count of each from
  `query --max_computation_steps=1` (the message gives the count: "BUILD file computation took
  N steps", `PackageFactory.java:381-387`; no bisection is needed), and `model.py`, my own
  model of `Eval.java`'s counting.
- Read: `debug/inspect.rs` (0073), `ComprehensionSlot`, the recording in `scope.rs:817-832`;
  for 0074 every patch site (`compiler/expr.rs` `expr`, `expr_uncounted`,
  `java_string_literal_sum`, the folding helpers :296-800; `compiler/stmt.rs` `stmt`,
  `stmt_direct`, `assign_target`, `assign_modify`, `module_top_level_stmt`; `compr.rs`
  :40-160; `module.rs` :113-240; `bc/compiler/expr.rs` and `stmt.rs` at the `Steps` arms,
  `write_bc_cb`, `write_for`; `evaluator.rs` :1073-1122; `parser_rd.rs` unary and binary
  operators). Java: `Eval.java` whole, `Parser.java:712-770, 1010-1052`,
  `StarlarkThread.java:196-232`, `Resolver.java:156-183`, `TargetDefinitionContext.java:270-330`.
- All in `~/.cache/blaze/work/review-ev1-debugger-3/` (programs, `model.py`, `probe2.py`,
  transcripts, `oracle.err`). One workspace, one output base per side, `--max_idle_secs=60`,
  `shutdown` after each series, `root-suite-5f68157` inactive at each start; the four output
  roots are deleted.

Not read: `thread_handler.rs` (`top_level_locals`), `blaze_starlark/src/debug.rs`, the
conformance tests' bodies except the rows of `patch_0074_computation_steps`, `call.rs`,
`args.rs` and `def.rs` beyond the lines that compile expressions, `def_inline.rs`, the
`InstrSteps` dispatch in the bytecode loop, patches 0080 and 0081 (after this commit). No test
was run.

## R2-1 to R2-4: closed

Round-2 probe: 41 pauses, build exit 0; 476 lines against the oracle's 482. Every difference is
the function `g` of leftover K-1 (7 places, below). Equal now: `STEPPING at defs.bzl:27:9` and
`frame lambda at defs.bzl:27:9` (R2-1); `inner` lists `z` only (R2-2); `scope local` /
`K: int = 1` at the `.bzl` top level (R2-3); `(+ 1 more)` on both syntax errors (R2-4); `y` on
the analysis thread (`y: int = 4` in `_impl`'s globals, `Evaluate y`), which was K-1 in round 2.

## Findings

### S1 (blocking)

**R3-1. A comprehension variable is listed after its comprehension when the call that made the
next frame starts with that comprehension.** Input (`pkg2/defs.bzl:6`, paused in `callee`):
```
    r = [h for h in fs][0](1)
```
Oracle, frame `caller at defs.bzl:6:27`: locals `name`, `fs`. Blaze: `name`, `fs`,
`h: function = <function callee …>`. The two other pauses are equal (`k` listed inside
`[callee(k) for k in [2]]`, no `m` after `{m: m for m in [3]}[3] + callee(4)`). Java: the
frame's location is the call's `(` (`Eval.java` `fr.setLocation(call.getLparenLocation())`),
and `ComprehensionBinding.inScope(loc)` tests that (`Resolver.java:168`, `StarlarkThread
.java:213`). Rust: `debug/inspect.rs` `frame_locals` takes `position.span.begin()`, the start
of the whole call expression (here column 9, the comprehension's `[`), not the `(` (column 27,
which Blaze already prints as the frame's location). Any call whose callee expression begins
with a comprehension (`[...][i](...)`, `{...}[k](...)`, `[...].method(...)` with a Starlark
callback) is affected; the reverse error (a variable missing) needs a call that begins before a
comprehension's first iterable and has its `(` behind it, which the same change repairs.
Expected: the position is the `(` of the call.

### Known leftover K-1 (assigned, not blocking), what the probe shows now

`Evaluate "def g(): return y\ng()"` in `helper`: oracle `int = 4` and `g` in six later frame
listings; Blaze answers with an error ("Blaze does not support binding 'g' to a value of type
'function' in the frozen module …") and binds nothing. At `a3071cd` the same statement ran and
`g` was visible on its thread. The ruling in `docs/decisions.md` names an error for rebinding an
existing global; refusing a new name whose value cannot be frozen is wider than its text. For
root to rule with K-1; I did not count it.

### Patch 0073 otherwise (faithful by reading)

- `frame_locals`: a position in another file than the function's is treated as "not in
  any comprehension" (`filter` on the file name), as Java's `inScope` does; fine. No other
  deviation found: cells are read through, slots copied from the parent are skipped
  (`DefInfo::parent`), parameters are slots, `SmallMap::insert` keeps the first place and the
  last value (`buildKeepingLast`), each comprehension binding gets its own slot (`add_scoped`),
  so `find` by slot is unambiguous.

### S3, S4

- S3: the fixer's scenario has no call that starts with a comprehension; `probe2.py` is one.

## Patch 0074 (step counting): PASS, by reading

**What Java counts** (`Eval.java:295, :547`): one step per statement `exec` runs and one per
expression node `eval` evaluates, before its parts. Nothing else. Consequences I checked in the
source and then against the oracle: an assignment target costs nothing for a name or a
sequence, and its object and key for `x[k]` (per iteration when it is a loop or comprehension
variable); `name op= e` evaluates the name (2 with the statement), `x[k] op= e` does not
evaluate `x[k]` as a node; `and`/`or` nest to the left, so every operator node of a chain is
counted before the first operand; a conditional counts one branch; `x.f(a)` is call, dot, `x`,
`a`; a lambda is one node plus its defaults, and its call one `return` statement plus the
body; defaults are counted where the `def` runs; `load` is its statement only; a parenthesis
is no node (`Parser.java:731-735`), `-1` is two nodes (:759-766), `"a" + "b"` of two literals
is one literal, also through parentheses and to the left of a chain (:1045-1052); built-ins
count nothing, their Starlark callbacks do.

**The ten programs.** `model.py` implements exactly these rules (on Python's AST) and gives
the oracle's number for all ten, so the rules above are what the pin does:

| program | covers | oracle | model |
|---|---|---|---|
| p1 | augmented assignment (name, index, list), tuple and nested unpacking, index targets | 87 | 87 |
| p2 | comparisons, `and`/`or` chains and short circuits, `not`, `not in`, conditionals, unary operators | 94 | 94 |
| p3 | slices of every shape, indexes, `%` formatting, string-literal sums (parenthesized, chained, mixed) | 107 | 107 |
| p4 | lambdas and nested `def`s with defaults, a `def` in a loop, `sorted(key = lambda)`, a called lambda | 129 | 129 |
| p5 | `for`: iterable, tuple and index loop variables, `continue`/`break`/`pass`, `elif`, empty iterable, `return` in a loop | 155 | 155 |
| p6 | comprehensions: nested `for`, several `if`, dict, index variable, empty and nested | 195 | 195 |
| p7 | built-in and Starlark calls: named, `*`, `**`, method chains, a bound method, a call of a call | 207 | 207 |
| p8 | docstrings, expression statements without effect, `;`, one-line `if`, bare `return` | 63 | 63 |
| p9 | `d[1, 2]` read, assigned and augmented | 60 | 60 |
| p10 | BUILD top level: two `load`s, comprehensions, a conditional, a global read in a function | 77 | 77 |

**Blaze, by reading** (`--max_computation_steps` is `unported!` in the binary of this commit, so
no program was run on Blaze; the patch's own six rows are oracle numbers I did not re-run).
`Compiler::expr` wraps every source expression node once and `Compiler::stmt` every statement
once; every place that compiles a source expression goes through `expr` (I listed its call
sites in the compiler; `expr_uncounted` is called by `expr` only), so the count per node is
Java's by construction.
The places where the tree differs from Java's were each checked: the dot of a method call
(2 on the call), `x[a, b]` (the tuple's step on `a`), `name op= e` (2 on the statement), a bare
`return` (no expression), a top-level expression statement (compiled as `return e`: 2 plus `e`,
as an expression statement), `load` (one step before `eval_load`), string sums
(`java_string_literal_sum` folds exactly Java's cases; the parser has no parenthesis node and
parses `-1` as `Minus(1)`, `and`/`or` left-associative), `in [..]` (list to tuple: same nodes),
`elif` (a nested statement). Evaluation count equals execution count of the `Steps`
instruction: no helper looks through the wrapper (`as_value`, `is_pure_infallible*`,
`is_iterable_empty`, `as_local_non_captured`, `as_type`, `as_string` all answer "no" for
`Steps`), so nothing is folded, dropped or read from a slot without running it, and
short-circuit operands, branches, loop bodies and per-iteration targets carry their
instructions inside the code that runs them. From this the ten programs give the model's
numbers on Blaze, except p9 at this commit, whose assignment and augmented assignment to
`d[5, 6]` are patch 0080 (the read `d[1, 2]` counts 5, as Java).

**With counting off**: `expr` returns `expr_uncounted`'s result untouched; the two unwrapping
matches (call, `Index2`) are the identity without a `Steps` node; the string sum uses
`reduces_to_string` as before; `stmt` adds nothing and takes the var-statement branch only when
counting; `eval_statement_mark` runs for a `load` only with a debugger or counting, and adds the
debug mark only with a debugger. No branch is taken and constant folding is as before.

Not blocking, for the wiring that follows:

- S3. The count is Java's only if every function a BUILD thread can run was compiled with
  counting on: every `.bzl`, the builtins `.bzl`, rule initializers. Java always counts (the
  package's `computationSteps` in metrics, `--max_computation_steps`, cquery's 500,000 limit,
  `StarlarkOutputFormatterCallback.java:228`), so counting has to be unconditional or the cached
  modules keyed by it. `TargetDefinitionContext.java:284-291` adds the package's earlier steps
  to the thread and sets the limit to the package limit plus one.
- S3. `patch_0074_computation_steps` should gain these ten rows; they cover index loop
  variables, `*`/`**`, method chains, statements without effect and the BUILD top level, which
  its six rows do not.
- S4. With counting on every expression costs an instruction and nothing is folded; the
  ruling already asks for the cost to be measured.

# Round 4 (debugger, at 94787e8)

Date 2026-12-03. Reviewer (Fable 5.2, read-only, no Cargo). Commit `94787e8` (code `9dc69a3`),
read with `git show 94787e8:<path>`. Binary `~/.cache/blaze/work/root-runs/blaze-94787e8`.

**Verdicts.** Debugger (R3-1, K-1's table, patches 0073 and 0074): **PASS at `94787e8`**.
Per patch:

| patch | line |
|---|---|
| 0080 | PASS. `parse_index_or_slice` is Java's `parseSliceSuffix` (`Parser.java:812-838`: `parseExpr` for the key and for a slice's start, `parseTest` for end and step); my 12 rows (7 printed lines, 5 errors) equal on both sides. |
| 0081 | PASS, by reading: `module.getGlobal(getName()) == this` by identity, in the frozen module or the module being executed; `callable_location` as described. The fixer's oracle rows were not run again. |
| 0082 | **STOP** (P82-1, P82-2 below): the binary prints a second frame for every error the patch moves, and the place is computed from the syntax, not from what ran. |
| 0083 | PASS for what it ports (`java_frame_call` in `with_call_stack` is Java's `fr.setLocation` at :715, :762, :788). S2 P83-1: a frame whose last call pushed no entry stands at the wrong place. |
| 0084 | PASS, by reading: the first differing byte decides unless one of the two is a lead byte of 0xEE or more, then UTF-16 units; byte strings (code points up to U+00FF) never get there. |
| 0085 | PASS, by reading, with S3 notes (below). No hook: one `Option` test per call and nothing else changes. |
| 0086 | In the commit, not in my list: 10 lines, read, nothing found; not compared with Java. |

## What I did

- Probe 2 of round 3 (`probe2.py`, binary changed only), Blaze side: 71 lines, identical to
  round 3's `oracle2.txt`. **R3-1 is closed.**
- The ten step-count programs through `query --keep_going --max_computation_steps=1`, both
  sides (below).
- Rows of my own for 0080, 0082 and 0083 (`ws/q80`, `qe1`-`qe5`, `r1`-`r13`), one `query
  --keep_going` over them per side; rows `r2`, `r7`-`r9` also on `blaze-ebfc600`.
- Read: `debug/inspect.rs` (`call_lparen`, `frame_locals`), `parser_rd.rs`
  `parse_index_or_slice`, `parse_test_list_tail`, `parse_type_expr`; the whole of
  `git diff ebfc600 94787e8 -- third_party/starlark-rust`; `debug/evaluate.rs`
  `eval_statements_in_module_with_extra`; `blaze_starlark/src/debug.rs` :40-175;
  `blaze_starlarkdebug/src/thread_handler.rs` :550-830; `loader.rs` `LoadMap::load`;
  `blaze_starlark/src/error.rs` `from_starlark`. Java: `Parser.java:300-320, 625-645, 800-840`,
  `Eval.java:286-292, 690-720`, `StarlarkThread.java:255-335`.
- All in `~/.cache/blaze/work/review-ev2-debugger-4/` (`run.sh`, `run2.sh`, `run3.sh`,
  `probe2.py`, the transcripts). One workspace and one output base per side,
  `--max_idle_secs=60`, `shutdown` after each series, `root-suite-5f68157` inactive at each
  start; the four output roots are deleted.

## Step counts through the flag

`BUILD file computation took N steps, but --max_computation_steps=1`, p1 to p10:

| | p1 | p2 | p3 | p4 | p5 | p6 | p7 | p8 | p9 | p10 |
|---|---|---|---|---|---|---|---|---|---|---|
| oracle | 87 | 94 | 107 | 129 | 155 | 195 | 207 | 63 | 60 | 77 |
| Blaze `94787e8` | 87 | 94 | 107 | 129 | 155 | 195 | 207 | 63 | 60 | 77 |

Exit 3 on both sides. The special case for `Index2` that patch 0074 had in the compiler is
gone with 0080 (the key is a tuple node now); p9 shows the count is unchanged.

## Patch 0080, rows (equal on both sides)

`d[1, 2]`, `d[1, 2, 3]`, `d[(1, 2)]`; `d[4, 5] = v`, `d[4, 5] += v`, `d[1, 2,3] += v`;
`e[1, 2], e[3, 4] = 5, 6`; a comprehension variable `e[7, 8]`; `d[1, 2 if True else 3]`;
`{...}[(0, 1), 2]`; a key over three lines. Errors, text and column: `[1, 2, 3][0, 1]` "got
tuple for sequence index, want int" 1:16; `"abc"[0, 1]` "got tuple for string index, want int"
1:12; `[1, 2, 3][0, 1:2]` "got tuple for start index, want int" 1:16; `[1, 2, 3][1,]`
"Trailing comma is allowed only in parenthesized tuples." 1:17; `(1, 2)[0:1, 2]` "syntax error
at ',': expected ]" 1:17. Type expressions keep `Index2` while `in_type_expr` is set
(`parse_type_expr`), by reading; no type annotation was run.

## Findings

### S1 (patch 0082, blocking for that patch)

**P82-1. Every error the patch moves prints a second frame, and a method loses "Error in
NAME".** `sorted([1], reverse = str(1))` (the patch's own first row), a BUILD file:

```
oracle        File ".../r8/BUILD", line 1, column 26, in <toplevel>
              Error in sorted: in call to sorted(), parameter 'reverse' got value of type 'string', want 'bool'
94787e8       File ".../r8/BUILD", line 1, column 26, in <toplevel>
              File ".../r8/BUILD", line 1, column 7, in sorted
              Error in sorted: ...
ebfc600       File ".../r8/BUILD", line 1, column 7, in <toplevel>      (one frame, the old column)
```
`"a b".split(len("x"), maxsplit = ...)`: oracle `Error in split: in call to split(), ...`, one
frame; `94787e8` two frames (`column 12, in split`) and `Error: in call to split(), ...`;
`ebfc600` one frame and `Error in split:`. Cause: `relocate` sets the last frame's location to
the inner call (`java_call.rs`, the 0082 block), and `EvalError::from_starlark` takes the
innermost callee for a builtin only when the error's span equals that location
(`error.rs:481-494`); they now differ, so the callee is printed as a Starlark frame at the
error's span, and "Error in" survives only where `call_identifier` finds a plain name. The
patch's test reads the frame's text in the interpreter and does not see Blaze's traceback.
Expected: one frame, as the oracle; a test at the level that prints.

**P82-2. The place is the last call in the text, not the last call that ran, and for a
positional argument it is taken after all positional arguments.**

| row | oracle column | `94787e8` | `ebfc600` |
|---|---|---|---|
| `sorted([1], reverse = len("") and str(2))` | 26 (`len(`) | 38 (`str(`, never called) | 7 |
| `sorted([1], reverse = 0 and str(2))` | 7 | 32 | not run (7 by the old rule) |
| `sorted([1], reverse = str(1) if False else 0)` | 7 | 26 | not run (7 by the old rule) |
| `exports_files(len("x"), [str(1)], licenses = None)` | 18 (`len(`) | 29 (`str(`) | not run |

The second and third rows were right before the patch. Java's place is a fact of the run
(`fr.setLocation` of each call that ran, `Eval.java:715, :762, :788`); `last_call_up_to` parses
the call again and walks its text. The positional case is marked `PORT` in the patch notes
without a ruling. Expected: the frame's location kept while the arguments are evaluated (the
`java_frame_call` of patch 0083 is that value, once per argument), or the deviation declared.

### S2

- **P83-1 (patch 0083).** `java_frame_call` follows only calls that go through
  `with_call_stack`. Rows, "'int' object is not callable": `x = 1` / `len("a")` / `x()`: oracle
  2:4, Blaze 1:1; `x = 1` / `str(x)` / `x()`: oracle 2:4, Blaze 1:1; `y = [len(str(k)) for k in
  [x]]` / `x()`: oracle 2:9 (`len(`), Blaze 2:13 (`str(`). Equal: a `def` whose last call is a
  `def` (`r4`). `len` and `type` push no entry (the 0085 notes say so for the profiler, not for
  this); why `str(x)` at the top level is not seen I did not find out. Before the patch these
  rows were wrong as well (at the call itself), so no regression. Also by reading: with a
  debugger attached Java sets the frame's location at every statement (`Eval.java:289-292`),
  which `java_frame_call` does not follow.
- **A1 (not a patch of this round; argument-check order, 0062).** `"abc".find(1 + len("x"),
  len("a"), end = 1)`: oracle "in call to find(), parameter 'sub' got value of type 'int', want
  'string'" (1:19); Blaze "find() got named argument for positional-only parameter 'end'"
  (1:11). Java checks each positional argument as it is added, before the named ones.
- **K-1, the `unsafe` in `bind_in_frozen_module`.** Sound by reading: None, bool, int, float,
  string and tuples are copied onto the binding's own heap before the "already frozen" test, so
  a kept value is one the statement read from the module's globals (the module's heap and those
  it references), from an earlier table entry of the same kind, or from the innermost
  function's `Globals`. The comment's claim rests on two things nothing checks:
  `predeclared_of_file` is the `Globals` the statement was compiled against
  (`top_frame_def_info_for_debugger().globals`), and no builtin returns a frozen value of
  another heap. Cheap to make certain: reference the heap of the `Globals` actually used.

### S3, S4

- S3 (0085): when `call_stack.push` fails (stack overflow) the hook has had `BeforePush` and
  gets no `BeforePop`, and the frame's `java_frame_call` stays `None` until the enclosing call
  returns. Only on a failing evaluation.
- S3 (0085): `len`, `type` and calls evaluated at compile time give the hook no event (declared
  for `len` and `type`).
- S3 (K-1): an int beyond 64 bits computed by the statement is refused with a text that says an
  int is accepted (`shareable_value` falls through to "type 'int'").
- S4 (K-1): a statement that binds two names writes the table once per name; a reader between
  the two sees one.

## K-1's table, the questions asked

| question | answer |
|---|---|
| can a value outlive its heap | No, by reading (and see S2 above). Each entry is an `OwnedFrozenValue`: the value with a `FrozenHeapRef` to a heap made for that statement, which owns the copies and references the module's heap and its predeclared names' heap. A reader copies the reference into its own module (`frozen_into`) before it uses the value, so clearing the table while a module still holds the value is fine. |
| who drops the table | `set_debugger` (install, replace, remove) clears it together with `MODULE_GLOBALS`; nothing else. |
| two threads | A `RwLock` around the map; readers clone the file's list. Two statements binding one name: the later wins, as in Java. |
| a later `load` | `LoadMap::load` is called when the `load` statement runs (`eval_load`) and reads the table then, so a binding made before the statement is seen and one made after is not: Java's `module.getGlobal` in `execLoad`. With bindings it hands out a derived module (the module's globals, then the table's names, the same frozen values, the module's extra value). Without a debugger: one lock read and a clone. The fixer's `followup` scenario shows the positive case; I did not run it again. |
| what Java keeps longer | Java's module keeps the name for as long as the `.bzl` value lives in the server; Blaze's table ends with the command (the ruling's "per command"). A later command without a debugger that re-evaluates a BUILD file loading such a name differs. Covered by the declared deviation; noted. |
| refusals | As ruled (rebinding a global of the module; a function, list or dict): error to the client, nothing bound, checked after the statement and before anything is kept. |

## Not read

`cpu_profiler.rs` and `heap_stamp.rs` (another review), `blaze_starlark/src/eval.rs` and
`semantics.rs` (the wiring of `--max_computation_steps`, another review), `def_inline.rs`, the
bytecode's call instructions, the conformance tests' bodies except `patch_0082`'s, the ruling's
text in `docs/decisions.md` (taken from the task), `thread_handler.rs` outside :550-830. The
scenarios `basic`, `review`, `followup` and `round2` were not run again. No test was run.
