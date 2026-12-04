# Response: Starlark debugger findings of the first review (D-1 to D-11)

Date 2026-12-02. Implementer (Opus 5.5). Answers `docs/reviews/2026-12-02-debugger-materializers.md`
(verdict STOP for the debugger at `bdc0ea3`). Materializer findings M-1 to M-4 belong to another
thread and are not answered here.

Tree: the working tree on HEAD `f0b1d65f` (checkpoint 48 and later commits) with the uncommitted
work of several agents; the files of this response are listed at the end. Blaze binary of the
probes: `target/debug/blaze` built from that tree at 14:05 (a copy in
`~/.cache/blaze/work/debugger-fix/blaze-bin` was used and removed after the runs, with both
output bases). `scripts/cargo-capped check --workspace --all-targets` passes on that tree (15:28).

Rulings applied (root, this task): the ruling of 2026-11-26 ("no interpreter patch") is
withdrawn for D-2; interpreter patches 0070 to 0072 are used (0073 and 0074 are not).

## Oracle evidence (all blocking findings)

Tool: `scripts/starlark-debug/e2e --scenario review --work <dir> --blaze <binary>` (new scenario;
the client's side is `scripts/starlark-debug/client --scenario review`; both are under
`scripts/starlark-debug/`, which is not a protected path). It writes the reviewer's probe
workspace, extended (`pkg/defs.bzl` adds `s2`, a postorder depset with two nested arrays, and
keeps `keyfn` called by the builtin `sorted`), runs the oracle and Blaze with
`--max_idle_secs=60`, one workspace and one output base per side, `build --jobs=4`, plays the
scenario over the real debug protocol and runs `shutdown` on each side.

Run of 2026-12-02 14:05 (work dir `~/.cache/blaze/work/debugger-fix/`):

| file | content |
| --- | --- |
| `dbg-review-oracle.txt`, `dbg-review-blaze.txt` | transcripts (requests, events, build exit code) |
| `dbg-review-oracle.stderr`, `dbg-review-blaze.stderr` | the builds' stderr |
| `dbg-oracle.txt`, `dbg-blaze.txt` | the earlier "basic" scenario (regression) |

Comparison: the two `review` transcripts are byte-identical (111 lines; build exit code 0 on both
sides); the two `basic` transcripts are byte-identical (77 lines). Stderr is equal except the
progress and timing lines (`Loading:`, `Analyzing:`, elapsed times), which I filtered out before
the diff.

Cases in the `review` transcript, per finding:

- D-1: `ListFrames` paused in `keyfn` under `sorted`: 4 frames, `sorted at <builtin>:0:0` with
  an empty global scope; the build exits 0.
- D-2: pauses at `defs.bzl:1:1` (module docstring), `defs.bzl:2:1` (`load`), `BUILD:1:1`
  (`load`), `STEPPING at defs.bzl:5:5` (INTO from `BUILD:2` stops at the function's docstring),
  `HIT_BREAKPOINT at defs.bzl:6:5` (`pass`).
- D-3: children of `s` (`order`, `directs: List = ["y", "x"]`, `transitives: List = []`) and of
  `s2` (`transitives: List = [[y, z], [w, v]]`, whose children are `NestedSet = [y, z]` and
  `NestedSet = [w, v]`).
- D-4: `[0]: UnmodifiableEntry = "a": 1`, and its children `key`, `value`.
- D-5: the conditional breakpoint error at `defs.bzl:7` and three `Evaluate` errors, one through
  the builtin frame (`File "<builtin>", in sorted`), all with Java's traceback.
- D-7: `st`'s children `f: builtin_function_or_method = <built-in function len>` and `g`.
- D-8: `Evaluate 'y = 3'` paused in `helper`; after INTO, `y: int = 3` is a global of the
  `keyfn` and `helper` frames (not of the BUILD file's `<toplevel>`), and `Evaluate 'y'` gives 3.

## Findings

### D-1 (S1) ListFrames with a built-in frame: fixed

- Cause: `local_variables_at_frame(i)` (upstream starlark-rust) counts native call-stack entries as
  frames of slots, so with `sorted` between two functions it read the wrong frame and panicked.
- Fix: starlark patch 0071, `Evaluator::locals_of_call_stack_frames()`. It walks the call stack
  and the frames of slots together and steps to the caller's frame only past a `def` or
  `lambda`. A native entry gives `None`. A captured local is read through its cell (Java
  `StarlarkThread.Frame.getLocals`, StarlarkThread.java:203, `Cell.x`).
- Blaze side:
  - `debug::frames` (`blaze_starlark/src/debug.rs`) gives each frame a `DebugFrameKind`
    (`TopLevel`, `Starlark { call_index }`, `Native`).
  - A native frame stands at its callable's location (patch 0066 `callable_location`, as
    `bazel_position`) or at `<builtin>:0:0` (Java `StarlarkThread.push`, StarlarkThread.java:295
    `fr.loc = fn.getLocation()`).
  - `list_frames_of` gives a native frame no locals and an empty global scope
    (`DebugEventHelper.getScopes`, DebugEventHelper.java:144).
- No panic leaves a paused thread registered: a guard in `pause_current_thread` removes the
  thread from `paused_threads` when the pause unwinds.
- Tests:
  - `patch_0071_locals_of_call_stack_frames` (conformance).
  - `test_list_frames_with_initialized_cell_request` (server test; no longer ignored).
- Oracle: case D-1 above, equal.

### D-2 (S1) No pause on `load`, docstrings, `pass`: fixed (interpreter patch 0070)

- Java (Eval.java:287-292) calls the debugger before every statement kind: assignment,
  expression, flow, `for`, `def`, `if`, `load`, `return`, type alias and var. Each call is at the
  statement's start, `load` and top-level statements included.
- Patch 0070, `Evaluator::before_each_statement`:
  - While the hook is installed, every source statement starts with a `StmtCompiled::DebugMark`
    (a no-op instruction `InstrDebugMark` carrying the statement mark).
  - Only those marks are kept, so the `PossibleGc` double mark of top-level statements is gone.
  - A top-level `load` runs a compiled mark before it binds.
  - A function body now starts with the mark, so it is no longer inlined at call sites (Java has
    no inlining: it pushes a frame).
  - Without the hook nothing changes.
- Blaze side:
  - `debug::install` uses `before_each_statement`.
  - The hook's dedup of the second top-level call is removed.
- Tests:
  - `patch_0070_hook_before_every_statement` (conformance). Its program has a module docstring,
    a `load`, a `def`, a function docstring, `pass`, `if True:` with an `elif`, a `for` over `[]`,
    an expression statement and a `return`. Each fires once, at its start, in Java's order, and
    the continued call is flagged.
  - Server tests `test_list_frames_with_initialized_cell_request` and
    `test_evaluate_request_resolves_globals_and_locals` (breakpoints on `pass`) are no longer
    ignored, and both pass.
- Oracle: case D-2 above, equal.

### D-3 (S1) Children of a depset: fixed

- `Depset.getDebugAttributes` (Depset.java:331) is ported as `DepsetGen::debug_attributes`
  (`blaze_starlark/src/depset.rs`). It gives the order's Starlark name, `getLeaves` and
  `getNonLeaves` from the node's array (a singleton's leaf; the empty array).
- The serializer (`blaze_starlarkdebug/src/serialization.rs`) shows these values:
  - `order`: a string.
  - `directs` and `transitives`: Java lists (`DebugObject::JavaList`: type `List`,
    `Printer.repr` of a list, children `[i]`).
  - Each non-leaf: a `NestedSet` (`DebugObject::NestedSet`: simple class name `NestedSet`, no
    children). Its description is `NestedSet.toString()` (NestedSet.java:565):
    `ImmutableList.toString()` of `toList()` in the parent's order (Java's `getNonLeaves` makes
    `new NestedSet<>(getOrder(), …)`), with each element's Java `toString()`
    (`blaze_actions::…::java_to_string`, now `pub`), truncated past `MAX_ELEMENTS_TO_STRING`.
- The silent `PORT: skipped … Depset.getDebugAttributes` line is removed.
- Tests: `test_simple_nested_set`, `test_nested_set_with_nested_children`
  (DebuggerSerializationTest port).
- Oracle: case D-3 above (both depsets), equal.

### D-4 (S1) Dict entry type and description: fixed

- Type: `UnmodifiableEntry`. That is the simple name of
  `java.util.Collections$UnmodifiableMap$UnmodifiableEntrySet$UnmodifiableEntry`: `Dict.entrySet()`
  is `Collections.unmodifiableMap(contents).entrySet()` (Dict.java:721), and `Starlark.classType`
  falls back to `getSimpleName`.
- Description: `Printer.repr` of a `Map.Entry`, which is `repr(key) + ": " + repr(value)`
  (Printer.java:206).
- Tests: `test_simple_map`, `test_nested_map`.
- Oracle: case D-4, equal.

### D-5 (S1) Tracebacks of evaluate and condition errors: fixed

- An error of a debugger statement is now Java's `getMessageWithStack()`
  (`thread_handler.rs::message_with_stack`):
  - First the paused thread's frames, outermost first, each at its current location: the paused
    frame at its statement, as `Eval.exec` sets it; a builtin at `<builtin>`.
  - Then the statement's own frames, whose top level is `<toplevel>` of `<debug eval>`.
- The entries of the paused part that `EvalError::from_starlark` built from starlark-rust's
  call stack are replaced. Before, that part showed `File "<builtin>", in helper` and
  `in None`.
- Oracle: case D-5 (four tracebacks), equal.

### D-6 (S2) Missing test classes: fixed

- `crates/blaze_starlarkdebug/tests/debugger_serialization_test.rs` ports DebuggerSerializationTest
  (11 tests: 9 pass, 2 ignored).
  - The ignored ones are `test_simple_array` and `test_nested_array`: no Java array reaches Blaze's
    debugger, because no Starlark value is one.
  - In `test_unrecognized_object_or_starlark_primitive_has_no_children`, the `new Object()`
    assertion uses a `NestedSet`, the one non-Starlark object Blaze's debugger shows that has
    no children.
  - Java's map and list inputs are a Starlark dict and Java lists (`DebugObject::JavaList`).
  - `DummyType` and `DummyTypeWithException` are Starlark values with the same struct fields.
- `crates/blaze_starlarkdebug/tests/debug_server_transport_test.rs` ports DebugServerTransportTest
  (2 tests, both pass).
- The two `pass` tests of the server test are no longer ignored (see D-2).

### D-7 (S2) Struct field holding a built-in function: fixed

- `get_structure_children` keeps every attribute except a method bound to the value itself
  (repr `<built-in method NAME of TYPE value>`, patch 0009). That is Java's
  `Structure.getFieldNames()`: struct fields, not methods such as `to_json`, `to_proto` or a
  `NativeInfo`'s.
- Before, the code filtered every `builtin_function_or_method`.
- Oracle: case D-7, equal.

### D-8 (S2) Evaluate: locals and the assignment binding: fixed (interpreter patch 0072)

- Patch 0072, `Evaluator::eval_statements_in_module`: Java's `execFile` in
  `Module.ofInnermostEnclosingStarlarkFunction`.
  - The frame's locals are not visible, so a local that shadows a global no longer reads as the
    local.
  - In the executing module, an assignment stays.
  - With another module's globals (a frozen module of another file), those globals are bound
    while the statement runs. The executing module is put back afterwards: names added since
    are removed from the end, so slot numbers stay right (upstream `eval_statements` hid names in
    the middle). The module's globals after the statement are returned.
- Blaze keeps those globals, for the evaluator that ran the statement, in its debugger hook
  (`debug::module_overlay`). Later frames and evaluations of that module see them.
- `private_value` (reading a live module's private globals) uses the same entry point, marked as
  servicing a request so that it cannot pause.
- Test: `patch_0072_eval_statements_in_module`.
- Oracle: case D-8, equal.
- Remaining deviation (S2, not observable in the probe): Java's module object is shared, so a
  global that a statement binds in another file's module is seen by every later thread that uses
  that module. In Blaze it is seen only by the evaluation that ran the statement, and a frozen
  module's code keeps reading its frozen globals.

### D-9 (S2) Unknown stepping value: fixed

- `continueExecution` passes `UNRECOGNIZED` through (`SteppingProto::try_from(..).ok()`).
- `resume_paused_thread` removes the thread from `paused_threads` before `convertSteppingEnum`
  fails, as Java's does (ThreadHandler.java:206-208). The thread is not released: it stays
  blocked, as Java's semaphore is never released.
- The listener then logs `Debug server listener thread died: java.lang.IllegalArgumentException:
  Unsupported stepping type` (when the transport is open), then the "listener thread closed"
  info, then closes the server.
- PORT note: Java's message continues with the Java stack frames of
  `Throwables.getStackTraceAsString`; Blaze prints its first line.

### D-10 (S2) `on_close` after a failed close: fixed

- `close_server` calls `callback.on_close()` only when `transport.close()` succeeded, and resumes
  all threads in every case (StarlarkDebugServer.java:131-144).
- `DebugServerTransport::close` treats `NotConnected` from `shutdown` as a successful close. Java's
  `Socket.close()` does not fail because the peer has gone; Rust's `shutdown` returns ENOTCONN
  then.
- `readClientRequest`'s verbose log of the end of the stream now prints `null`, as Java's does.

### D-11 (S2) Oracle evidence: fixed

- The `review` scenario above covers every blocking finding and D-7, D-8.
- The tool is `scripts/starlark-debug/e2e` (new options `--scenario basic|review` and
  `--work <dir>`) with `scripts/starlark-debug/client` (`--scenario`).

### S3 items

- `test_analysis_reset_with_breakpoint_deletes_skyframe_file_node` is still ignored, for the
  graph-listener reason. That reason is outside this area.
- The two `pass` server tests are no longer ignored.

### S4

`dependency_map_producer.rs:394` belongs to the materializer thread.

## Tests (commands and counts, tree above)

- `scripts/cargo-capped test -p blaze_starlarkdebug`: 33 passed, 0 failed, 2 ignored:
  - server test: 22 passed;
  - serialization: 9 passed, 2 ignored;
  - transport: 2 passed.
- `scripts/cargo-capped test -p starlark_conformance`: 98 passed, 0 failed, 0 ignored. That
  includes `patches.rs` 70/70, among them patch_0070, 0071 and 0072.
- `scripts/cargo-capped test -p blaze_runtime --test starlark_debug_integration_test`: 3 passed,
  1 ignored.
- `scripts/cargo-capped test -p blaze_starlark depset` (focused): 9 passed.

## Files

- Interpreter (each changed line marked `BLAZE PATCH 0070`/`0071`/`0072`):
  - `third_party/starlark-rust/starlark/src/eval/runtime/before_stmt.rs`
  - `eval/runtime/evaluator.rs`
  - `eval/compiler/stmt.rs`
  - `eval/compiler/module.rs`
  - `eval/bc/compiler/stmt.rs`
  - `eval/bc/instr_impl.rs`
  - `eval/bc/opcode.rs`
  - `debug/inspect.rs`
  - `debug/evaluate.rs`
  - `third_party/starlark-rust/PATCHES.md`
- Blaze:
  - `crates/blaze_starlark/src/debug.rs`
  - `crates/blaze_starlark/src/depset.rs`
  - `crates/blaze_starlarkdebug/src/{serialization,thread_handler,server,transport}.rs`
  - `crates/blaze_starlarkdebug/Cargo.toml`
- Tests:
  - `crates/blaze_starlarkdebug/tests/{debugger_serialization_test,debug_server_transport_test}.rs`
    (new)
  - `crates/blaze_starlarkdebug/tests/starlark_debug_server_test.rs`
  - `crates/starlark_conformance/tests/patches.rs`
- Outside the area: `crates/blaze_actions/src/analysis/starlark/starlark_custom_command_line.rs`
  (`java_to_string` made `pub`).
- Tools: `scripts/starlark-debug/{client,e2e}`.

# Debugger, round 2

Answers "# Round 2 (debugger, at a3071cd)" of the review. Tree: the working tree of 2026-12-03
(checkpoint 50 and later, uncommitted); binary `target/debug/blaze` built 11:0x, copied to
`~/.cache/blaze/work/debugger-fix/blaze-bin` for the probes.

Evidence:
- The reviewer's `probe.py`, run from a copy (`~/.cache/blaze/work/debugger-fix/r2/`, only the
  work directory and the binary changed), against the reviewer's `oracle.txt` (482 lines).
- The same loop as scenario `round2` of `scripts/starlark-debug/e2e` (both sides run anew).

Result:
- `round2`: 482 against 480 lines. Every line is equal except K-1 (3 lines, see the follow-up):
  `y` and `g` in the global scope of `_impl` on the analysis thread, and `Evaluate y` there.
  The 5 lines `<function g>` / `<function g from //pkg:defs.bzl>` are equal now (below).
- Scenarios `basic` (77 lines) and `review` (111 lines) are still byte-identical.

## R2-1 (S1) Lambda body announced at `lambda`: fixed

- With the statement hook installed, the synthesized `return` of a lambda gets the body's span
  (Java `ReturnStatement.make(body)`, Resolver.java:848; its start is the body's,
  ReturnStatement.java:35).
- File: `third_party/starlark-rust/starlark/src/eval/compiler/expr.rs` (marked
  `BLAZE PATCH 0070`, part of that patch). Without the hook the span is the whole lambda's, as
  before.
- Test: `patch_0070_lambda_body_mark` (a body on the next line pauses at 2:5; `lambda: 2` at
  its `2`).
- Oracle: `round2` (`STEPPING at defs.bzl:27:9`, frame `lambda at defs.bzl:27:9`), equal.

## R2-2 (S1) Captured variables as locals: fixed (patch 0073)

- `Evaluator::locals_of_call_stack_frames` leaves out the slots a nested function copies from
  its parent (`DefInfo::parent`); these are Java's free variables (`fn.getFreeVar`), not
  locals. A local captured by a nested function is still shown, read through its cell.
- File: `debug/inspect.rs`.
- Test: `patch_0073_comprehension_and_free_variables_in_locals` (`inner` shows no locals,
  `outer` shows `x` and `inner`; oracle values).
- Oracle: `round2` and `followup`, equal.

## R2-3 (S1) `load` bindings of a `.bzl` top level: fixed

- The `<toplevel>` frame's local scope now has:
  - the names the file's `load` statements bind file-locally (Resolver.java:1170), in binding
    order, once bound;
  - then the top level's comprehension variables in scope (Java: locals of the toplevel
    function; `Evaluator::locals_of_module_top_level`, patch 0073).
- BUILD files bind loads globally, so their top level has none.
- File: `crates/blaze_starlarkdebug/src/thread_handler.rs` (`top_level_locals`).
- Oracle: `round2` (`scope local` / `K: int = 1` at `defs.bzl:37:1`) and `followup` (`y: int =
  7` at the `.bzl` top level while a call in `r = [f(y) for y in [7]]` runs), equal.

## R2-4 Missing "(+ N more)": fixed

- Cause: not the parser port. `blaze_starlark::debug::check_statement` returned the parse
  errors alone. Java's `Starlark.execFile` calls `Program.compileFile`, which resolves the file
  also after parse errors (the parser's error expression is an `Identifier`). Its errors are the
  parser's followed by the resolver's (Program.java:101), so `y +` has two.
- Fix: `check_statement` uses the existing `syntax::java::compile_errors` (Program.compileFile).
  `SyntaxError.Exception.getMessage`'s "(+ N more)" was already ported in the three places that
  form it:
  - `debug.rs` `check_statement`;
  - `error.rs` `syntax_errors_message`;
  - `blaze_repo_rules/src/bzlmod/vendor_file_function.rs`.
- The other users of the Java front end follow Java already:
  - `.bzl` compilation resolves after parse errors (BzlCompileFunction.java:216-234 has no
    `file.ok()` check; `eval.rs` `compile_and_resolve`). Oracle, `x = y +` in a `.bzl`: three
    errors (`syntax error at 'newline'`, `name 'y' is not defined`, `contains syntax errors`).
  - BUILD files stop at parse errors (PackageFunction.java:1367). Oracle, `y +` in a BUILD:
    one error.
  - cquery's `--starlark:expr` stops at parse errors (StarlarkOutputFormatterCallback.java:175).
- Test: `blaze_starlark` `debug::check_statement_tests::syntax_and_resolver_errors_are_counted`
  (oracle texts `syntax error at 'newline': expected expression (+ 1 more)`, `'z' redeclared at
  top level (+ 1 more)`).

## Inlining without a debugger: no defect

- Patch 0028 already switched call inlining off (`eval/compiler/call.rs`, `CallCompiled::call`:
  `try_inline` behind `if false`). Every Starlark call is a frame, with or without the debugger.
- What remains of `def_inline.rs` is `try_type_is`. It replaces a call of
  `def f(x): return type(x) == "s"` by the test, which cannot raise an error, so no traceback
  changes. With the hook such a body starts with a statement mark and is not replaced.
- Oracle case, no debugger (`~/.cache/blaze/work/debugger-fix/syn/`): `defs.bzl`
  `def f2(v): return v // 0` / `def g(x): return f2(x)`, BUILD `g(1)`. Both sides print the
  same three-frame traceback (`<toplevel>` BUILD:2:2, `g` defs.bzl:5:14, `f2` defs.bzl:2:14,
  `Error: integer division by zero`); stderr equal except progress lines. Blaze side: the
  reviewer's binary `blaze-a3071cd`, since the patches change nothing without the hook.
- Test: `patch_0070_inlining_and_tracebacks`. A frozen module's one-expression function called
  by another of its functions has its own frame (call-stack depth 4, with and without the
  hook), and an error in such a body has the callee's frame.

## S4: fixed

`StmtCompiled::DebugMark` is now the last variant of the pagable enum. The opcode `DebugMark`
stays before `End`, which must be last (`BcOpcode::COUNT`).

## Leftover K-1, partly fixed

A function that a debugger statement defines in another file's module now prints as
`<function g from //pkg:defs.bzl>`, as in Java:
- `eval_statements_in_module_with_extra` (patch 0072) makes that module's extra value (Java:
  its client data) the executing module's while the statement runs, and restores it
  afterwards. Patch 0067 then names it.
- Oracle: the 5 lines of `round2`, equal.
- The rest of K-1 is in "# Debugger, follow-up" item 1.

## Tests (2026-12-03)

- `scripts/cargo-capped test -p starlark_conformance --test patches`: 73 passed, 0 failed.
- `scripts/cargo-capped test -p blaze_starlarkdebug`: 35 passed, 2 ignored (the two array tests).
- `scripts/cargo-capped test -p blaze_starlark --lib check_statement`: 1 passed.

# Debugger, follow-up

Root's five items of 2026-12-02.

## 1. A global bound in another file's frozen module (K-1): needs a ruling

What Java makes observable (oracle, scenario `followup`; transcripts
`~/.cache/blaze/work/debugger-fix/dbg-followup-{oracle,blaze}.{txt,stderr}`). While `helper` of
`//pkg:defs.bzl` is paused (called from `//pkg:BUILD`), `Evaluate "g = 5"` and `"y2 = 3"`:

| | oracle | Blaze |
| --- | --- | --- |
| later frames on the same thread (`helper`) | `g: int = 5`, `y2: int = 3` | equal |
| the module's own code afterwards: `get_g()` (`def get_g(): return g`), printed by the BUILD | `get_g() = 5` | `get_g() = 1` |
| another package's thread (`//pkg2`, loaded during analysis) listing frames of `f` | globals `g: int = 5`, `y2: int = 3` | not reached (next row) |
| a later `load("//pkg:defs.bzl", "y2")` in `//pkg2:BUILD` | loads, `y2 = 3` printed | fails ("does not contain symbol"), build exit 1 |
| `Evaluate y` on the analysis thread in `_impl` (`round2`) | `4` | `name 'y' is not defined` |

Java's module object is shared and mutable: `Module.setGlobal` from `execFile` changes the
module every user holds. That covers the module's running code (functions read globals from
the module at run time), every later frame listing, and `Eval.execLoad`'s `module.getGlobal`.

What Blaze cannot do without unfreezing a frozen module:
- `FrozenModule` slots are immutable, and code compiled for a frozen module reads its globals
  as constants: `optimize_on_freeze` replaces a module global by its frozen value in the
  bytecode. A rebinding could only be seen if:
  - module-global reads went through a mutable indirection (no constant folding of module
    globals while debugging);
  - the frozen heap accepted new values from a paused thread's heap. A list bound by the
    debugger lives on that thread's mutable heap; sharing it with other threads would need it
    to be frozen.
  - `load` consulted the indirection.
- What Blaze does now: the binding is seen by the evaluation that ran the statement (frames and
  evaluations of the same thread), as round 2 confirmed.
- Possible without unfreezing (if wanted): a per-command, process-wide table of debugger
  bindings per frozen module, holding frozen values only, read by frame listings, evaluations
  and `load` on every thread. It would cover rows 3 to 5 for values that can be frozen at the
  time of the statement. It would not cover row 2 (the module's running code), nor a mutable
  value.

Ruling requested: unfreeze (large: compiler and heap changes in the interpreter), the
process-wide table (rows 3 to 5 for frozen values), or declare the remaining rows a deviation.

## 2. Comprehension variables in locals: fixed (patch 0073)

- Java's `getLocals` keeps a comprehension variable only when the frame's location is in the
  comprehension's lexical scope and not in its first iterable (`ComprehensionBinding.inScope`).
  Of two locals with one name it keeps the last one shown, at the first one's place
  (`buildKeepingLast`).
- Interpreter changes:
  - The resolver records each comprehension variable's slot with the comprehension's span and
    its first iterable's (`ScopeNames::comprehension_slots`, `DefInfo::comprehension_slots`,
    `ComprehensionSlot::in_scope`).
  - A frame's position is the call site of the frame above it. The innermost frame stands at a
    statement's start, never in a comprehension.
  - The module's top level has these locals too (`locals_of_module_top_level`).
- What Java shows at the pin (oracle, `followup`):
  - inside `[f(x) for x in [p + 10]]`, paused in `f`: the caller lists `x: int = 13`;
  - in the first iterable (`[x for x in f([p])]`): no `x`;
  - `[f(p) for p in [k]]` shadowing the parameter `p`: `p: int = 5` at the parameter's place;
  - after the comprehensions (`d = 1`): none;
  - at a `.bzl` top level during `r = [f(y) for y in [7]]`: `scope local` / `y: int = 7`.
- Test: `patch_0073_comprehension_and_free_variables_in_locals`, on these oracle values.
- Oracle: `followup`, equal on all of these.

## 3. "listener thread died" and "Error shutting down": declared deviation (ruling 2026-12-02)

Java prints `Throwables.getStackTraceAsString(e)`. Blaze prints its first line,
`Throwable.toString()`, and leaves out the JVM frames that follow:
- `Debug server listener thread died: java.lang.IllegalArgumentException: Unsupported stepping
  type`;
- `Error shutting down the debug server: java.io.IOException: <OS message>`.

Rust's ` (os error N)` suffix is left out (`server.rs` `java_io_exception_line`, unit test
`io_exception_line_is_class_and_os_message`). The class of the second is `java.io.IOException`
as `Socket.close` declares it; the JDK's close can throw a subclass, which I cannot check here.
That path is reached only when `shutdown` fails with something other than ENOTCONN.

## 4. A float in a NestedSet description: fixed

- `java_to_string` (`crates/blaze_actions/src/analysis/starlark/starlark_custom_command_line.rs`,
  outside my area) no longer calls `unported!("StarlarkFloat.toString")`. `StarlarkFloat
  .toString` is `format(v, 'g')`, which is also its `repr` (StarlarkFloat.java:51, :56), and the
  interpreter's float repr follows it (patch 0008, oracle-backed).
- This also changes `Args.add` of a float in command lines, which went through the same
  function.
- Test: `nested_set_of_floats` (debugger serialization test).
- Oracle: `followup`, `transitives: List = [[0.1, 1e+100], [+inf, 2.0]]`, equal.

## 5. `test_analysis_reset_with_breakpoint_deletes_skyframe_file_node`: still ignored, the hook does not suffice

- The Java test collects FILE keys from listener events whose context is `Reason.INVALIDATION`.
  These are the `GET_BATCH` events that `InvalidatingNodeVisitor` raises when it reads the
  nodes it deletes or dirties: `graph.getBatch(null, Reason.INVALIDATION, keys)` at
  InvalidatingNodeVisitor.java:312, :356, :481.
- `inject_listener_at_start_of_next_build` delivers the listener. But:
  - `blaze_skyframe::graph_listener::Reason` has no `Invalidation`;
  - `blaze_skyframe/src/invalidation.rs` (`DeletingNodeVisitor` `enqueue`/`delete`, and the
    dirtying visitor) emits no `GET_BATCH`.
- Missing (in `blaze_skyframe`, another agent's crate): `Reason::Invalidation`, and a
  `notify_graph_listener!(graph, key, GetBatch, Before, Context::Reason(Reason::Invalidation))`
  for each key at those three Java sites.
- The test's ignore reason now says this. Once those events exist, the test body is the Java
  one with the listener from `inject_listener_at_start_of_next_build`.

# Materializers

By the analysis/metrics implementer (ea-8), in the working tree after `f4a50c6`.

**M-1: fixed.** `MaterializedDepsInfo(deps = ...)` accepts every `Sequence`: list, tuple and
`range` (`crates/blaze_analysis/src/providers/materialized_deps_info.rs`, the constructor).
`repr(MaterializedDepsInfo(deps = range(0)))` gives `struct(deps = [])` on both sides (provider
probe case 31, `~/.cache/blaze/work/ea-8/prov-run.sh`).

**M-2: oracle comparison added.**
- **Setup.** Probe `~/.cache/blaze/work/ea-8/mat-run.sh`, run on both sides with
  `--experimental_dormant_deps` and `@bazel_tools` overridden by a copy of the oracle's embedded
  tools that adds `materializer_rule_allowlist`. The real tools lack it, as noted in the review.
  The workspace is the `basicMaterializerRule_works` case (a `binary` over two components and a
  materializer choosing two of four dormant ones), plus an aspect over `deps`.
- **Equal on both sides:**
  - The build with `--aspects`: the `ctx.attr.deps` the binary sees, the targets the aspect
    visits, and the outputs (`aaa.txt`, `a_yes.txt`, `b_yes.txt`, `zzz.txt`).
  - `cquery 'deps(//:bin)'`, including the allowlist and platform edges.
  - `cquery //:component_selector --output=starlark` with the provider keys.
- **What differs:**
  - The order of the aspect's `print` lines: Java analyses in parallel.
  - The action-cache line, left over from an earlier run.
  - The re-analysis of the `cquery`, Blaze in one-process mode.
- **A finding along the way.** Without `--experimental_dormant_deps` the oracle reports
  `Error: 'attr' value has no field or method 'dormant_label_list'` (column 36). Blaze reports
  `Error in dormant_label_list: ...` (column 55): the flag-guarded method exists in Blaze and fails
  inside the call. That is blaze_packages' `attr` module; reported to root.

**M-3: no change; Blaze matches Java.**
- **No restart in normal evaluation.** Blaze's evaluator blocks on a missing dependency and
  computes it in place, so a function is never restarted for one. "Missing" at
  `dependency_map_producer.rs` (the materializer step) means a dependency in error without
  `--keep_going`, after which the evaluation stops.
- **Error bubbling.** The only rerun is error bubbling. There Java also discards every compute
  state before rerunning the functions: `ParallelEvaluator.bubbleErrorUp`, "Remove all the compute
  states so as to give the SkyFunctions a chance to do fresh computations",
  `stateCache.invalidateAll()`, `skyframe/ParallelEvaluator.java:293-295`. So the materializer
  runs again in Java too. No case remains where Java calls it once and Blaze twice.

**M-4: ported; it shows Java's crash.**
- **Empty list.** `MaterializedDepsInfo.deps` and `repr` follow `NativeInfo` (legacy fields from
  the `deps` struct field). An empty list reads as `[]`.
- **Non-empty list in Java.** `Starlark.fromJava` copies the list of Java `Either` objects with
  `StarlarkList.copyOf`, which rejects the first element: `InvalidStarlarkValueException`,
  reported as a crash. The oracle prints
  `FATAL: bazel crashed due to an internal error ... invalid Starlark value: class
  com.google.devtools.build.lib.util.Either$LeftEither` and exits 37. This applies to reading
  `deps`, `repr`, `==` and hashing alike.
- **Blaze.** It now panics with the same text and exits 37 (probe target `//:reader`; both sides
  equal).
- **cquery.** `cquery --output=starlark` printing `providers(target)` of a materializer target
  therefore crashes in both. The provider keys alone print equal.

## 6. Starlark computation steps (root's item of 2026-12-03): patch 0074

What Java counts at the pin (net/starlark/java/eval/Eval.java):
- one step for every statement `Eval.exec` executes (:295): every kind, `load`, `pass`,
  docstrings, `def`, var statements and type aliases included, each time it runs;
- one step for every expression `Eval.eval` evaluates (:547), recursively and only when
  evaluated. Short-circuits and the untaken branch of `a if c else b` are not counted; the
  iterables, conditions and bodies of a comprehension count each time they run, as do default
  values when a `def` or `lambda` runs.
- Expressions Java evaluates without a node of their own are not counted: an augmented
  assignment's `x[i]` (it evaluates `x` and `i`); the tuple of a `for` or assignment target.
  An augmented assignment to a name evaluates the name (+1).
- Java's parser folds `"a" + "b"` into one string literal (Parser.java:1045), so that is one
  expression.
- Nothing else increments `steps` except `incrementExecutedSteps` (Bazel's symbolic macros,
  TargetDefinitionContext). The limit check is `++steps >= stepLimit` at each increment, with
  "Starlark computation cancelled: too many steps".
- `--max_computation_steps` is checked after the BUILD file ran (PackageFactory.java:381,
  "BUILD file computation took N steps, but --max_computation_steps=M"), which gives the exact
  count of a program.

How Blaze gets the same count:
- `Evaluator::enable_computation_steps` makes the compiler emit Java's steps for the code it
  compiles from then on. They are counted on the evaluator that runs the code (Java: the
  thread):
  - every source expression is wrapped in `ExprCompiled::Steps(1, e)` (`InstrSteps` before the
    expression's code);
  - every statement starts with `StmtCompiled::Steps(1)` (2 for `name op= e`);
  - a top-level `load` runs a step first;
  - a var statement (`x: T`, parsed as `if 0: x = 0` by patch 0030) is its step alone.
- Two places where starlark-rust has no node for one of Java's:
  - a method call `x.f(...)` counts the dot with the call (Java: call, then dot, then `x`, with
    nothing between);
  - the tuple key of `x[a, b]` counts right before `a`.
- `"a" + "b"` follows Java's parser folding, not starlark-rust's wider chain folding (case
  `"a" + ("b" + "c")`).
- Kept exact against compile-time shortcuts: the wrapper is not a constant, a local or pure, so
  constant folding, dropped effect-free statements, constant `if`/empty `for` folding,
  speculative execution of builtins, `len`/`type` intrinsics and the `type(x) ==` call-site
  replacement do not skip an evaluation. Call inlining has been off since patch 0028.
- `InstrSteps` counts one step at a time with Java's check, so a limit stops at the same
  expression as Java.
- Without `enable_computation_steps` nothing is emitted and compilation is unchanged; with it
  and no limit, the cost is the per-node instruction and the lost folding.

API (for the server thread; names on `starlark::eval::Evaluator`):

| Java (`StarlarkThread`) | Blaze (`Evaluator`) |
| --- | --- |
| (counting is always on in Java) | `enable_computation_steps(&mut self)`: call before compiling; needed on every evaluator whose code a BUILD thread runs (BUILD files and every `.bzl`, whose functions are compiled by the `.bzl`'s evaluator) |
| `getExecutedSteps()` | `executed_steps(&self) -> u64` |
| `incrementExecutedSteps(long)` | `increment_executed_steps(&mut self, u64)` |
| `setMaxExecutionSteps(long)` | `set_max_execution_steps(&mut self, u64)` |
| `getMaxExecutionSteps()` | `max_execution_steps(&self) -> u64` (`u64::MAX`: none, Java `Long.MAX_VALUE`) |

The error is a plain evaluation error with Java's text, "Starlark computation cancelled: too
many steps".

Evidence:
- `patch_0074_computation_steps`: six BUILD files, `x = 1` and five that call a `.bzl` function
  (statement kinds, operators, short-circuits, conditionals, index, slice, dot, method call,
  `for` with `continue`, empty `for`, comprehensions, lambdas and defaults, nested `def`, a
  `sorted(key = lambda)` callback, string-literal folding, constant `if`, a `type(x) ==`
  function).
- The oracle counts: 2, 55, 56, 61, 35, 20, from `bazel query --max_computation_steps=1` in
  `~/.cache/blaze/work/debugger-fix/steps/ws` (packages p1 to p6, files `../oracle-steps*.txt`).
  I also checked p2 and p6 by hand against the rules above.
- `patch_0074_step_limit_and_no_counting`: the limit's error text and count, and no counting
  without `enable_computation_steps`.

Found on the way (not fixed, needs its own patch number): `d[1, 2]` on a dict fails in Blaze
with "Operation `[,]` not supported on type `dict`". Java's key is the tuple `(1, 2)`.
starlark-rust compiles `x[a, b]` as a two-index operation (`ExprP::Index2`, `at2`) that no
Bazel value supports. The fix is to compile it as `x[(a, b)]`.

# Debugger, round 3 items (rulings of 2026-12-03)

## K-1: names a debugger statement binds in a frozen module

As ruled:
- **A new name** that a debugger statement binds in the module of another file (a frozen
  module) goes into a per-command table (`blaze_starlark::debug::DEBUG_BINDINGS`, cleared when
  the command's debugger is replaced). It holds a frozen value, so every thread can use it:
  - later frame listings of that module's functions on any thread (`module_globals`);
  - `Evaluate` on any thread (its globals list);
  - a later `load` of the name (`LoadMap::load` reads from `debug::module_for_load`: the frozen
    module's globals followed by the table's names, with the module's extra value; Java's
    `Eval.execLoad` reads `module.getGlobal` when the `load` runs).
- **What can be shared:** None, bool, int, float, string and tuples of these are copied onto a
  frozen heap. A value already frozen is kept as it is: the module's own values, and those of
  the modules it loaded or of its predeclared names. The table's heap references their heaps.
  A name already in the table can be bound again.
- **Refused, nothing bound, error to the client** (`thread_handler.rs` `bind_in_frozen_module`):
  - Rebinding a global the frozen module has (its running code would go on reading the old
    value): `Blaze does not support rebinding 'NAME' of the frozen module of FILE from the
    debugger: the module's running code would keep the old value (declared deviation)`.
  - Binding a value that cannot be frozen on its own (a list, a dict, a function the statement
    defines, ...): `Blaze does not support binding 'NAME' to a value of type 'TYPE' in the
    frozen module of FILE from the debugger: only a value that can be frozen on its own (None,
    a bool, an int, a float, a string, a tuple of these, or a value of a loaded module) is shared
    with other threads (declared deviation)`.
  - The check runs after the statement and before anything is kept: either all of the
    statement's bindings are kept, or none.
- **Unchanged:** a statement evaluated in the module the thread executes (a pause at a file's
  top level, or in a function of that file) binds in that live module, as in Java.
- **Replaced:** the per-evaluator overlay of round 1.

Declared deviation (oracle table; scenario `followup`, `Evaluate "g = 5"` and `"y2 = 3"` in
`helper` of `//pkg:defs.bzl`, where `g` is a global of that module):

| | oracle | Blaze |
| --- | --- | --- |
| `Evaluate "g = 5"` (rebinding) | binds; `get_g()` then returns 5 | error above; nothing bound; `get_g()` returns 1 |
| `Evaluate "y2 = 3"` (new name, an int) | binds | binds (table) |
| frames of `f` on `//pkg2`'s thread | `g: int = 5`, `y2: int = 3` | `g: int = 1`, `y2: int = 3` |
| `load("//pkg:defs.bzl", "y2")` in `//pkg2:BUILD` | loads, `y2 = 3` | loads, `y2 = 3` |
| `Evaluate "def g(): return y\ng()"` in `helper` (scenario `round2`; `g` new) | binds the function and answers `int = 4`; `g: function = <function g from //pkg:defs.bzl>` then shows in the global scope of every later listing of the module's frames, on the loading thread and on the analysis thread (`_impl`), 6 listings | error above (type `function`); nothing bound; `g` in no listing. (At `a3071cd` the function was bound and seen on its own thread only: a binding one thread sees would differ from Java silently, so it is refused; ruling of 2026-12-03) |

Oracle (2026-12-03, binary built from the working tree at 16:3x; transcripts
`~/.cache/blaze/work/debugger-fix/dbg-{followup,round2}-{oracle,blaze}.txt`):
- `basic` and `review`: equal.
- `followup` differs only in the rebinding refused above: the `Evaluate "g = 5"` answer and
  `g: int = 1` (oracle 5) in two later listings. `y2` is in the `//pkg2` thread's frames, the
  `load` of `y2` succeeds (`y2 = 3` printed), and the build exits 0 on both sides.
  `get_g() = 1` (oracle 5).
- `round2` differs only in the refused function binding: the answer of `Evaluate "def g():
  return y\ng()"`, and `g` missing from six later global listings. `y: int = 4` now shows in
  `_impl`'s frame on the analysis thread, and `Evaluate y` there gives 4, as in the oracle
  (K-1 was 3 lines in round 2).

## Patch 0080: `x[a, b]` is `x[(a, b)]`

The parser builds the key as an unparenthesized tuple, as Java's `parseExpr` does, outside type
expressions (see PATCHES.md 0080).

Oracle rows (`~/.cache/blaze/work/debugger-fix/steps/ws`, packages q1 to q4,
`oracle-0080.txt`):
- index, assignment, augmented assignment with two and three elements:
  `("a", "b", "c", "ax", 3)`;
- `[1, 2, 3][1, 2:3]`: "got tuple for start index, want int";
- `(1, 2)[1,]`: "Trailing comma is allowed only in parenthesized tuples.";
- `y[0, 1] = 3` on a list: "got tuple for list index, want int" at the `=`.

Test: `patch_0080_tuple_subscript_key`. `dict[str, int]` in a type annotation still parses.

## Patch 0081: `isGlobal` and a callable's location (for the analysis thread)

- `starlark::eval::DefModule::is_global(function: Value, eval: &Evaluator) -> Option<bool>`:
  Java `StarlarkFunction.isGlobal()`, `module.getGlobal(getName()) == this`. It reads the frozen
  module, or the module `eval` executes while the function's module still runs. `None` for a
  non-function.
- `starlark::eval::DefModule::callable_location(value: Value) -> Option<FileSpan>`: Java
  `StarlarkCallable.getLocation()`. A `def`'s name or a `lambda` keyword (patch 0024's
  `declaration_span`), or a native callable's own location (patch 0066); `None` for
  `Location.BUILTIN`. The start is what Java prints:
  `blaze_starlark::error::Location::of_span_start` gives file, line and column.
- Java's `isToplevel()` is package-private at the pin and true only for a file's `<toplevel>`
  function. The analysis checks that need "top-level function" (`map_directory`,
  StarlarkActionFactory.java:1077; `Args.add_all(map_each=)`, Args.java:379) use `isGlobal`.
- Test: `patch_0081_function_is_global_and_location` (top-level `def` while the module runs and
  after freezing, a lambda, a nested `def`, an alias, a builtin).


# Debugger, round 3 (at ebfc600)

## R3-1 (S1) Comprehension scope tested at the call's start: fixed (patch 0073)

- `frame_locals` (`debug/inspect.rs`) now tests a comprehension variable's scope at the
  frame's position as Java has it: a call's left parenthesis (`CallExpression.getLparenLocation`,
  the frame's location while the call runs).
- The new `call_lparen` finds the first `(` after the called expression. It skips blanks, line
  continuations, comments and the `)` of a parenthesized callee, the same rule as Blaze's
  `Location::bazel_position` for a traceback's call frame.
- Before, the start of the call expression was used, so `r = [h for h in fs][0](1)` listed `h`
  in the caller's locals.
- Test: `patch_0073_comprehension_and_free_variables_in_locals`, new row
  `r2 = [h for h in [f]][0](8)` (no top-level local).
- Oracle:
  - The reviewer's second probe (copy in `~/.cache/blaze/work/debugger-fix/r3/`, `probe2.py`,
    binary of the working tree): 71 lines, byte-identical to the reviewer's `oracle2.txt`.
  - Scenario `followup` gained the case (`defs.bzl:30`): `frame <toplevel> at
    <WS>/pkg/defs.bzl:30:25` with the global scope only, equal on both sides.
  - The other differences of `followup` and `round2` are the declared K-1 ones; `basic` and
    `review` are equal.
- M-5 (traceback column of a failing builtin call) is a separate item that uses the same rule.
  It comes next.

## Patch 0074: the review's ten step-count programs

- `patch_0074_computation_steps_review_rows`: the reviewer's programs p1 to p10
  (`~/.cache/blaze/work/review-ev1-debugger-3/ws`) with the oracle's counts 87, 94, 107, 129,
  155, 195, 207, 63, 60, 77. All are equal; p9's `d[5, 6] = 7` needs patch 0080.
- Test count: patches 80 passed.

## K-1 unit test

`blaze_starlarkdebug` `thread_handler::tests::debugger_bindings_in_a_frozen_module`:
- a string and a tuple bound from one evaluator's heap are seen from another evaluator, after
  the first heap is gone, and by a later `load` through `LoadMap`;
- rebinding `g` and binding a list are refused with their errors, and nothing of either
  statement is bound;
- the table goes with the command's debugger.

## Patch 0081 against the oracle

Oracle (`~/.cache/blaze/work/debugger-fix/fn/ws`, rule implementations passing a lambda, a
nested `def` and a top-level `def`):
- `Args.add_all(map_each = f)`: "the map_each function (declared at defs.bzl:7:20) must be
  declared by a top-level def statement" for the lambda (its `lambda` keyword), and at
  `defs.bzl:5:9` for the nested `def` (its name). No error for the top-level `def`.
- `ctx.actions.map_directory(implementation = f)`: the same locations with "the function
  (declared at ...)". No error for the top-level `def`.

This confirms that `isGlobal` is Java's test. `patch_0081_oracle_map_each_and_map_directory_rows`
gives `is_global` false at 7:20 and 5:9 and true at 1:5 on the same layout.

# Round 4 (P82-1, P82-2, P83-1, 0085 S3)

Fixer's response, 2026-12-03. Tree: HEAD `6be7a678` + working tree. Binary for the rows:
`~/.cache/blaze/work/debugger-fix/p82/blaze-p82` (`target/debug/blaze` built from that tree).

## P82-1 and P82-2 (patch 0082, STOP)

- Cause of P82-1, as the review says: `relocate` moved the builtin's frame and left the error
  without a span, so the span the instruction gave it later differed from the frame's location;
  also the location spanned from the `(` to the end of a call, text that Blaze's
  `call_identifier` (and the conformance renderer) read as a call (`(type(x))` printed `Error in
  type:`).
- Cause of P82-2: the place was taken from the call's text.
- Fix (PATCHES.md 0082, rewritten): the frame's location after each argument is recorded at run
  time (`InstrJavaArgsBegin` / `InstrJavaArgMark` / `InstrJavaArgsReady`, the value of patch
  0083's `java_frame_call`) for calls with named or `*`/`**` arguments in which a later argument
  can run a call; the error stands at the mark after the argument whose addition raised it (the
  named argument it names; a positional parameter's argument from the builtin's documented
  parameters; the `*args` or `**kwargs` that supplied it), if that call lies inside the call's
  parentheses, else at the call's own `(`. The location is the `(` alone, and a builtin's error
  gets the same span, so Blaze prints one frame and `Error in NAME:`.
- Rows through the binaries (`scripts/starlark/interp-diff binary`), against the oracle. The
  tool compares print output, outcome and BUILD-file error texts per package but not the
  tracebacks of errors raised in a `.bzl` file, so I also compared every traceback in the two
  stderr files, package by package (`~/.cache/blaze/work/debugger-fix/p82/tb.py`):

| case set | checkpoint 51 (`blaze-ebfc600`) | this tree |
|---|---|---|
| whole interp corpus (566 cases, 1132 packages): packages identical | 1132 | 1132 |
| whole interp corpus: tracebacks identical | 686 of 697 | 697 of 697 |
| `~/.cache/blaze/work/debugger-fix/p82/cases` (46 cases, 92 packages: my m5 rows c1 to c12, your r1 to r13, 20 order cases, `type(x)` as a statement): packages identical | 59 | 72 |
| the same cases: tracebacks identical | 15 of 71 | 48 of 71 |

  No package or traceback identical at checkpoint 51 differs now. Your rows: r2 to r13
  identical (r2 26, r6 18, r7 16, r8 26, r9 37, r10 7, r11 7; r3, r5, r12 2:4, r13 2:9); r1
  differs (A1, the argument-check order). Mine: c1 to c11 identical in BUILD and `.bzl`; c12
  (the `join` order) differs. What still differs: the argument-check order (r1, c12 and 7 order
  cases, plus 3 where a later argument's `print` runs or a `fail` wins) and the callable check
  or method lookup before the arguments (10 packages, `print` output and the place). Both are
  the next patches.
- Test at the level that prints: `patch_0082_builtin_binding_error_frame_location` renders with
  `blaze_starlark::error::EvalError::from_starlark` and compares the frame lines and the last
  line with the oracle's (r2, r7 to r11, a failing positional argument before `*args`, c1 inside
  a function: two frames, `line 2, column 37, in f`).
- ScriptTest unchanged (Latin1 92/95 chunks, 2697/2697 strict, 2768/2784 resilient; Unicode
  91/95, 2624/2625, 2766/2783). The ten step counts through `--max_computation_steps=1` with the
  binary: 87 94 107 129 155 195 207 63 60 77, equal to the oracle's.

## P83-1 (patch 0083)

`len` and `type` instructions now set the frame's location; the compiler no longer evaluates or
drops a call Java makes (the top-level `str(x)` was evaluated at compile time because `x` was
already set; `type(x)` for effect was dropped; `type(x) == t`, `len`/`type` of constants and
`"{}".format(x)` were rewritten). Rows r3, r5, r12, r13 and `type(x)` as a statement are
identical; `patch_0083_not_callable_at_the_frame_location` checks them as Blaze prints them.
With a debugger attached Java also sets the location at every statement (`Eval.java:289-292`);
not followed yet (noted).

## 0085 S3

A push that overflows the stack is not shown to the hook (`CheapCallStack::is_full` checked
first) and the caller keeps its `java_frame_call`. `len` and `type` push an entry when a hook is
installed (patch 0087, `patch_0087_len_and_type_push_with_a_hook`; the printed error of a
failing `len` is the same with and without a hook).

## Not done in this round

A1 (argument-check order) and the callable check before the arguments: the next patches. K-1:
the two debug assertions and big ints in the table.

## After round 4: A1 and the remaining P82 rows (patch 0089), the byte-strings rule (0088)

- A1 (`"abc".find(1 + len("x"), len("a"), end = 1)`): Java's `ArgumentProcessor` order is
  replayed (`java_builtin_binding`): `sub`'s type error at 1:19, as the oracle. The callable
  check and the method lookup now precede the arguments, and an error Java raises while adding
  an argument is raised before a later argument with effects is evaluated (PATCHES.md 0089).
- Rows (`~/.cache/blaze/work/debugger-fix/p82/cases`, 55 cases, now in tests/data/interp): 55 of
  55 equal on Bazel's interpreter. Whole corpus (621 cases) through the binaries
  (`~/.cache/blaze/work/debugger-fix/p89/blaze-p89`): 1242 of 1242 packages and 776 of 776
  tracebacks identical to the oracle. The ten step counts are unchanged.
- `--internal_starlark_utf_8_byte_strings=false`: PATCHES.md 0088 (ruling of 2026-12-03).

## Round 4, the remaining notes

- K-1's `unsafe` (PATCHES.md 0090): the table's heap now references the heaps the evaluator
  gives (`Evaluator::debugger_statement_heaps`: the `Globals` the statement was compiled
  against, and every heap its module and heap reference; a builtin hands out another heap's
  frozen value only through the APIs that add that reference), so both assumptions hold by
  construction; `predeclared_of_file` is no longer used for it. Ints beyond 64 bits are copied
  (`num_bigint::BigInt`); the K-1 unit test binds 2^70.
- With a debugger attached Java sets the frame's location at every statement (PATCHES.md
  0091): oracle scenario `scripts/starlark-debug/e2e --scenario stmtloc` equal on both sides
  (a BUILD file's `x()` after `len("a")` at 4:1, a `def`'s at 5:5); the four earlier scenarios
  unchanged (the oracle numbers its threads differently between its own runs; two fresh runs
  number them as Blaze does).
