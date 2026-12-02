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
