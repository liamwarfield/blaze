# Response to docs/reviews/2026-12-04-ports-55.md, F2.1 (interpreter)

Fixer's response, 2026-12-04. Tree: checkpoint 55 (8a38014) plus the working tree.

## F2.1 (S1): an interrupt during Starlark evaluation is not honoured

### Cause

Two gaps, both present since the first checkpoint:

1. The interpreter had no check at Java's points. Java's `StarlarkThread.checkInterrupt`
   (`interruptible && Thread.interrupted()`, then `InterruptedException`) runs at four places,
   not two: the start of every function body and file top level (`Eval.java:66`), after each
   `for` iteration that goes on (`:142`), at every call (`:671`) and at every comprehension
   clause (`:889`). starlark-rust only polled an embedder's `is_cancelled` hook every 1000
   instructions.
2. Blaze never connected the thread's interrupt to the evaluator. blaze_starlark has
   `EvalOptions::cancelled` (installed as that hook), but no production caller sets it. The
   history (`git log -S`) shows it set only in blaze_starlark's own integration test, from
   `9014aeed` (the first commit of blaze_starlark) to now. `blaze_runtime`'s
   `register_interrupt_flag` has bridged the command thread's interrupt only to the query
   engine's flag (from checkpoint 27), never to a Starlark evaluator. Checkpoint 54's change to
   these lines (`352f1fb8`, "one constructor for every Starlark evaluator") moved four copies
   of the same hook installation into one; it removed no caller.

So no checkpoint, 54 or earlier, ever stopped a running Starlark evaluation on SIGINT. This is
not a regression.

### Fix: interpreter (patch 0095, done)

- `starlark::eval::register_java_thread_interrupt(source)`: the embedder's source of the calling
  thread's interrupt status, a `JavaThreadInterrupt` (the flag that `Thread.interrupt()` sets,
  and the embedder's `Thread.interrupted()`). Each evaluator takes the status of the thread
  that makes it.
- `Evaluator::java_check_interrupt`: one relaxed atomic load. When the flag is set it calls
  `interrupted()`, which clears the status as Java does, and fails with "Evaluation cancelled".
  blaze_starlark already reads that error as `EvalErrorKind::Cancelled`, and its callers (rule
  implementation, BUILD and `.bzl` loading, macros, repository rules, module extensions,
  `map_each`, `build_info` translation) already turn it into an `InterruptedException`.
- The checks are at Java's points:
  - every call instruction, and every loop iteration through `report_forward_progress`;
  - `InstrContinue`, which ends each iteration of a `for` statement and of a comprehension;
  - calls compiled to instructions: `len`, `type` (`java_intrinsic_call`), `type(x) == "..."`,
    `"...".format(x)` and `isinstance`;
  - a `def`'s body after its arguments are bound, which also covers functions that builtins call;
  - a file's top level.
- Test: `patch_0095_thread_interrupt_stops_the_evaluation`. Another thread sets the flag after
  200 ms, during `for i in range(10**9)` without calls, a top-level comprehension, a loop of
  `def` calls, and a loop of `len`/`type`. Each case ends with "Evaluation cancelled" within a
  second, and the status is cleared. The other 92 patch tests and the rest of the conformance
  crate pass.

### Fix: Blaze (waiting for leave to edit blaze_starlark)

Two changes in blaze_starlark (the sweep thread's crate) are needed, plus a Cargo dependency.
No cycle: blaze_shell reaches only blaze_cmdline, blaze_protos, blaze_util and blaze_vfs.

1. Registration. `new_evaluator` installs, once per process, `register_java_thread_interrupt`
   with `blaze_shell::thread_interrupt::current_flag()` and `interrupted` (the same pattern as
   patch 0094's reader). `current_flag` is new in blaze_shell: the current thread's own flag,
   or the one it adopted.
2. Adoption. `run_on_evaluation_thread` has 33 callers, and runs the evaluation on a new thread
   with its own, never-set flag. That thread must adopt the caller's status
   (`ThreadInterrupt::current()` before the spawn, `caller.adopt()` in it), as blaze_exec's
   `on_evaluation_stack` already does for actions. Without this, the interrupt reaches the
   Skyframe worker but not the evaluation it waits for.

The reviewer's four oracle cases (build in analysis and in loading, query, cquery;
`~/.cache/blaze/work/review-ports-55/tools/`) can show the fix only after these two changes.
They have not been run.

### Cost

The added work is one `Option` test and one relaxed atomic load per call and per loop
iteration. It has not been measured yet: re2's `query //...` loads will be timed (as for 0089)
once the embedder side is in.

## Blaze side (blaze_starlark, the sweep thread), 2026-12-04

Working tree on top of `87a85055` (checkpoint 55 plus later work), uncommitted. Binary: a
debug build of that tree, `~/.cache/blaze/work/sweep-2/bin/blaze-int`.

### Changes

1. `crates/blaze_starlark/Cargo.toml`: dependency on `blaze_shell`. It makes no cycle:
   `cargo tree -p blaze_shell` reaches no blaze_starlark.
2. `crates/blaze_starlark/src/eval.rs`:
   - `install_java_thread_interrupt()`, called once per process in `new_evaluator` next to
     patch 0094's reader. It registers `register_java_thread_interrupt` with a source that
     returns `blaze_shell::thread_interrupt::current_flag()` and `interrupted`.
   - `run_on_evaluation_thread` takes `ThreadInterrupt::current()` before the spawn. The
     `starlark-eval` thread holds `caller.adopt()` while `f` runs, as blaze_exec's
     `on_evaluation_stack` does. The evaluator, made on that thread, takes the caller's flag.
3. Test `interrupt_of_the_calling_thread_stops_the_evaluation`
   (`crates/blaze_starlark/tests/integration_test.rs`). The test thread runs a `.bzl` with a
   10^9-iteration loop through `run_on_evaluation_thread`; another thread interrupts the test
   thread after 200 ms. The evaluation ends with `EvalErrorKind::Cancelled` within 10 s (0.2 s
   measured), and the caller's status is cleared afterwards.
   - blaze_starlark: 126 passed, 0 failed, 0 ignored.

### Oracle cases

Two probes, each run on the oracle and on Blaze:
- the reviewer's `probe-int`: SIGINT 6 s into each command, then build, query and cquery in
  the same server;
- `~/.cache/blaze/work/sweep-2/int-probe.sh`: the same for a repository rule and a module
  extension, each spinning in a Starlark loop.

| Case | Oracle | Blaze | Text |
| --- | --- | --- | --- |
| action (genrule `sleep 60`) | 8 | 8 | |
| analysis (rule implementation loop) | 8, "build interrupted" | 8, "build interrupted" | equal |
| fetch (`rctx.execute sleep`) | 8 | 8 | |
| loading (`.bzl` top-level loop, build) | 8 | 8 | Blaze adds the traceback ending "Evaluation cancelled" (below) |
| query (`.bzl` loop) | 8, "query interrupted" | **7**, load error | differs (below) |
| cquery (rule implementation loop) | 8, "build interrupted" | 8, "build interrupted" | equal |
| repository rule (Starlark loop) | 8 in 0.2 s | 8 in 0.2 s | equal |
| module extension (Starlark loop) | 8 in 0.2 s | 8 in 0.2 s | Blaze adds the traceback (below) |

The build, query and cquery after every interrupted command exit 0 on both sides (the server is
alive and normal).

### Left: the interrupt seen as an error in two places (other threads' crates)

Both are where a caller treats the interpreter's `EvalErrorKind::Cancelled` as an
`EvalException` instead of Java's `InterruptedException`:

- `crates/blaze_sky_loading/src/bzl_load.rs:1683` (`execAndExport`). A cancelled `.bzl`
  evaluation is reported as an error event (the traceback) and then as `execution_failed`
  ("initialization of module ... failed"). Java's `executeBzlFile` lets the
  `InterruptedException` through: no event, and the command ends as interrupted.
  - Under `build`, the command still ends interrupted (exit 8), with the extra traceback.
  - Under `query` (keep-going), the load error wins: exit 7 and "error loading package" instead
    of exit 8 and "query interrupted".
- `crates/blaze_repo_rules/src/bzlmod/runnable_extension.rs:546`. A cancelled evaluation with
  no `context.abort` becomes `BodyError::Eval` (the traceback is printed). It should be
  `BodyError::Interrupted`. The exit code is already right (8).

### Cost

Cold `query --keep_going //...` of re2 (a fresh output user root each run, five rounds per
binary, alternating). Both are debug builds: checkpoint 55's `blaze-8a38014` against
`blaze-int`.

| Binary | Runs (s) | Median (s) |
| --- | --- | --- |
| checkpoint 55 | 21.2, 18.9, 21.0, 23.3, 30.0 | 21.2 |
| `blaze-int` | 23.0, 19.4, 21.4, 16.6, 20.0 | 20.0 |

There is no difference above the noise of the shared machine; the spread within each binary is
16.6 s to 30.0 s. A CPU-bound check (a 2·10^7-iteration loop in a `.bzl`, three runs per binary)
varied from 20.6 s to 45.2 s and does not resolve a difference either. Each check costs one
relaxed atomic load, and its effect is below what this machine can show. A release-build
in-process measurement would be needed for a finer number.
