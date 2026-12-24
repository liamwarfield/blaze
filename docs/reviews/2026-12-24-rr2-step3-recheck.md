# Re-check: rr2 step 3 (include scanner on its pool) and exec-6's F1 step

Reviewer role: review sub-agent (read-only), Fable 5.2, the same role that wrote
`docs/reviews/2026-12-24-rr2-step3.md`. Written Thu Dec 24 01:51 MST 2026 (from `date`).

Verdict: **PASS**, for step A together with exec-6's recut of step B (`f1.diff` `f214516d`).
The step B diff I was first given (`f1.diff` `bcd3b4bb`) does not pass: it has two S1 faults,
R1 and R2 below, which the recut closes. Details at the end.

Nothing was run: no Cargo, no build, no probe. Every statement below comes from reading. A
PASS here says the code matches the Java as far as reading shows; the first run is still
owed.

## What the verdict is bound to

| Step | File | sha256 |
|---|---|---|
| A, as given | `cdiff/rr2s3/before-remote9/step3.diff` | `d67793438d954a4d7c4dea1155212034cd9a3c02af7b7926e40e00772d0d132e` |
| A, rebased by test-port | `cdiff/rr2s3/step3.diff` | `330ffce668f83f2d…` (the prefix root gave; the file hashes to it) |
| B, recut (passes) | `exec-6/stage/f1/f1.diff` | `f214516d77a7db537649d12b737c94f8f1e10d8da6181c96a73c4b9fce097220` |
| B, as given (does not pass) | `exec-6/stage/f1/approved-bcd3b4bb/f1.diff` | `bcd3b4bb6128bc36b770c34c56124535cf775e343bc99aca5236510a6953f458` |

- The two step A diffs have byte-equal added and removed lines (`grep '^[+-]'`, then `diff`).
  Their `new/build.rs` copies (`7b72749b`, `45fcb02a`) differ by one line, the
  `remote.register_remote_execution_service(...)` call that another landed step removed from
  the tree. The verdict covers both.
- The recut appeared at 01:49, after I had finished reading `bcd3b4bb`. I then read its
  report (`report-2026-12-24-f1-diff-v2.md`, `51c83c6d`) and `v1-v2.txt` (`6a3123b3`) whole.
  `discovery_env.rs` is unchanged between the two cuts.
- Staged files of the recut: `out/skyframe_action_executor.rs` `26d39019`,
  `out/action_execution_function.rs` `c576aca9`, `out/discovery_env.rs` `a88d8168`.

## Bases

- Step A: at the start, all eleven `orig/` files were byte-equal to `git show fdc9c48f:<path>`
  and to the tree. After the rebase, `orig/build.rs` is the tree's file (`54b58ffc`), not the
  commit's (`4fceef7f`, kept as `before-remote9/orig-build.rs`). The other ten still equal
  both. `diff -u orig new` gives exactly the added and removed lines of the rebased
  `step3.diff`.
- Step B: the three base files equal `fdc9c48f` and the tree (`a4cd526d`, `60763c36`,
  `0c52f344`). `diff -u` of each base against `out/` gives exactly the added and removed
  lines of `f1.diff`; I checked this for both cuts.
- Steps A and B share no file.

Line numbers below: `new/` is step A's staged file (for `build.rs`, the rebased copy; the
copy as given is one line further down), `out/` is the recut of step B.

## What was read, and what was not

Read whole: the first report; both cuts of `f1.diff` (the recut as `v1-v2.txt` over the
first); the six owner diffs of step A; the diffs from `approved-e2e32800/` to `new/` for
`legacy_include_scanner.rs` and `mod.rs`; the re-cut report (`2075c668`); exec-6's plan, its
two diff notes and its held-run report; I3's answers `rr2s3-f1-env`, `rr2s3-recut-aqv` and
`rr2s3-f1-engine-calls` (`832dff25`, which arrived while I was reading); test-port's
wait-site note; `docs/decisions.md` entry 2026-12-24 01:27.

Read in part: staged `skyframe_action_executor.rs` (the lookup, the slot, `discover_inputs`,
the context), `action_execution_function.rs` (the discovery block, `get_input_dep_keys`,
`check_inputs`, the lost-inputs arm), `discovery_env.rs`, `new/build.rs:985-1160` and
`:1820-1865`, `new/cquery.rs`, `new/cpp_include_scanning_context_impl.rs:300-440`,
`new/legacy_include_scanner.rs` (the guard, `process`, `process_async`, the changed tests),
the tree's `blaze_skyframe/src/environment.rs:770-960`.

Java at the pin: `skyframe/SkyframeInputMetadataProvider.java:40-195`,
`skyframe/ActionExecutionFunction.java:640-770`, `:347-348`, `:453`, `:533`,
`includescanning/LegacyIncludeScanner.java:585-630`, `:660-667`, `:756-766`, `:780-840`,
`:856-864`, `:895-900`, `:952-960`, `includescanning/IncludeScanningModule.java:312-352`,
`buildtool/ExecutionTool.java:240-248`, `:405-440`, `:474-486`, `:588-612`,
`buildtool/BuildTool.java:400-432`, `:505-524`, `:560-592`, `:606-680`,
`concurrent/ExecutorUtil.java:104-119`, `exec/ExecutorLifecycleListener.java:50-57`,
`rules/cpp/CppCompileAction.java:586-596`,
`includescanning/CppIncludeScanningContextImpl.java:120-127`.

Not read: the answers of Analysis 2 and server-5; the report of the blaze_buildtool hunk;
`evaluator.rs` beyond the end-of-function check at `:5465-5481` (I3's line cites for the
engine are taken from its answers, not re-derived); pre-existing markers outside the changed
hunks; `held.diff` in either directory; exec-6's second note to I3
(`i3-f1-engine-calls-v2`), to which no answer existed when I finished.

## Step B: the two faults of `bcd3b4bb`, and the recut

### R1 (S1 in `bcd3b4bb`; closed in `f214516d`). The second-pass loop had no bound when the missed key is already in the environment

I found this before I3's answer arrived; I3's F-b is the same fault. I confirm it and add a
second way to reach it.

- A miss on a pool thread records key K. The drain calls `env.lookup_deferring(&[K])`. That
  function asks the engine only for keys not yet in `requested` (tree `environment.rs:879`).
  For a K the environment already holds, nothing is deferred, the stored entry is read, and
  `env.values_missing()` stays false. The loop then continues. The next pass asks the
  evaluator's graph again, which still has K not done, and the same happens. Each pass is a
  whole `discover_inputs`.
- How K gets into `requested` while the graph has it not done:
  1. K was completed by an earlier pass and rewound again (I3's sequence).
  2. K is a direct dep requested before discovery and rewound since; this needs no second
     rewind. `get_input_dep_keys` requests `artifact_key(...)` itself when the scheduling
     dependencies are a singleton (`out/action_execution_function.rs:1370-1371`, Java
     `ActionExecutionFunction.getInputDepKeys`, `:403`). Scheduling dependencies are not put
     in the input map (`:1187` adds only the inputs), so a lookup of that header reaches the
     Skyframe path. A compile action whose only declared header is generated is this case.
- The loop ended only when K was done in the graph again. With a K whose re-execution fails
  under keep_going it did not end.
- Java: within one run, `env.getValue(K)` for a key already requested returns the value the
  environment holds, and `tryLookup` keeps it (`SkyframeInputMetadataProvider.java:92`,
  `:101`). Java never misses twice on such a key.
- The ruling of 01:27 accepts one superfluous pass. This was an unbounded number.

The recut:

- `request_recorded_miss` now puts the value into `skyframe_lookups` when the lookup returns
  one (`out/skyframe_action_executor.rs:5231-5241`). The next lookup of K is answered by the
  memo, before the graph (`:5290-5303`). That is Java's `:101`.
- `discovery` is not held at that point (its guard ends with the `let ... else` at
  `:5228-5230`), so the stated order, `skyframe_lookups` first, is not reversed.
- The new comment at the `continue` (`out/action_execution_function.rs:920-936`) gives a
  termination argument that I followed and agree with: a pass continues only after a miss on
  a key the memo does not hold; such a key is either held by the environment (kept at once)
  or deferred and completed, after which the next pass reads it from the graph or misses once
  more and finds it held; a key that ends missing after `complete_deferred` leaves the loop
  with null. The false claim about the engine is gone.
- The new test
  `blaze_only_a_miss_of_a_key_the_environment_holds_is_answered_from_it_in_the_next_pass`
  gives the stub graph one answer, so a second graph read would panic. Its expectation
  follows Java `:92` and `:101`, not Blaze output.
- It also shortens the accepted difference: a value that became done between the two Java
  calls is kept by the same line, so the extra pass does not miss again.

### R2 (S1 in `bcd3b4bb`; closed in `f214516d`). A lost-inputs failure without keep_going left the deferred dep, and the function could then return null

This is I3's F-a. I read the path and confirm it.

- `complete_deferred` ran only if the result was `Ok` or keep_going held. But
  `Err(ExecutionFailure::LostInputs(_))` is not a throw: its arm calls `handle_lost_inputs`
  (`out/action_execution_function.rs:605`), which returns
  `to_null_if_missing_dependencies_else_reset()` (`:708`), that is `Ok(None)` when the rewind
  plan has missing deps. With a deferred dep left and no dep in error the engine's end check
  fails (`evaluator.rs:5475-5481`).
- Java: `catch (LostInputsActionExecutionException e) { return handleLostInputs(...) }`
  (`ActionExecutionFunction.java:347-348`), ending at `:533`. The pool thread's `getValue`
  had registered the dep; the null return is an ordinary restart.

The recut: `complete_deferred` is skipped only for `Err(Interrupted)` and for
`Err(Exception(_))` without keep_going (`out/action_execution_function.rs:911-919`).
`ExecutionFailure` has four variants (tree `skyframe_action_executor.rs:368-381`), so the
other arm covers `Ok`, `LostInputs` and `RestartNode`. The comment says why. There is no test
of this arm; exec-6 says what a fixture would need and lists it as TEST row 55. That is an
honest S3 (N6).

## The first report's findings

| | Was | Now |
|---|---|---|
| F1 | S1, blocking | Closed by `f214516d`. Not closed by `bcd3b4bb` (R1, R2). |
| F2 | S2, blocking | Closed |
| F3 | S2, blocking | Closed |
| F4 | S2, blocking | Closed |
| F5 | S2 | Closed |
| F6 | S2 | Closed |
| F7 | S3 | Closed (marked honestly; the port itself stays open as row 1) |
| F8 | S3 | Closed |
| F9 to F14 | S4 | Closed |

### F1 in depth (step B's recut, then step A, in the tree)

The path of a miss on a pool thread:

1. `extract_inclusions_from_file` reads the metadata (tree `include_parser.rs:1097-1103`).
   The lookup takes `skyframe_lookups`, asks the graph, and on `None` calls
   `request_through_discovery_env` (`out/skyframe_action_executor.rs:5290-5299`).
2. Under `discovery`: the slot is open and the thread has no lent environment, so the key is
   recorded, `missed_off_thread` and `env_dropped` are set, and `MissingDepExecException` is
   returned (`:5373-5376`). The environment is not called. Every later lookup in the window
   sees `env_dropped` and throws without recording (`:5356`), as Java's `env == null` does
   (`SkyframeInputMetadataProvider.java:89-90`).
3. The task's error ends the scan. `process_async` returns only after every task has ended
   (`AwaitTasksOnExit`, `new/legacy_include_scanner.rs:726-737`, `:1200-1201`).
4. `find_additional_inputs` opens a new context call after the scan
   (`new/cpp_include_scanning_context_impl.rs:405-408`). That call first requests the
   recorded key and copies `missed_off_thread` (`out/skyframe_action_executor.rs:5673`);
   `values_missing()` is `env.values_missing() || missed_off_thread`
   (`out/discovery_env.rs:148`).
5. Back in the function, `request_recorded_miss` runs again (a no-op if step 4 ran), then the
   loop (`out/action_execution_function.rs:870-938`).

The questions:

- **Can a recorded key be left unrequested?** Not on a path that returns. A key is recorded
  only in the open window; the window encloses `discover_inputs`; no task outlives it; the
  drain follows every return of `discover_inputs`, `Ok` or `Err`. It is left after an
  interrupt (the key is put back and the function returns Interrupted) and on unwind. I3
  answers the unwind (its Q1: the claim is not released, and nothing hangs). I did not trace
  whether a compute state with a key left by an interrupt can meet
  `with_skyframe_allowed`'s `check_state!` in a later run; the evaluation is ending then.
- **Can the loop fail to end?** In `bcd3b4bb`, yes (R1). In the recut I found no way.
- **Can "Missing dep without skyframe request" fire falsely?** I found no path. The read at
  step 4 happens after all tasks have ended, and it counts the miss even when the value is
  done by then. This rests on step A's guard: without `AwaitTasksOnExit` a late task could
  record after the drain.
- **Can "Input discovery returned null but no more deps were requested" fire falsely?** No.
  A pass with an off-thread miss either continues or leaves `env.values_missing()` true, and
  the check after the loop (`:939-953`) is unchanged.
- **A miss on the function's own thread** makes the same calls as before
  (`get_values_and_exceptions`, then `env_dropped` on `None`); a lock replaces the atomic.
  One case moves: a lookup made on the function's thread while a context call is open reads
  as "not the lending thread", because `get_discovery_env` takes the pointer out of the slot
  for the call (`out/discovery_env.rs:52-56`, `:67-72`). Before, it threw with nothing
  requested; now the key is recorded and requested by the drain, at the cost of a pass. I
  found no metadata lookup inside a context call in the staged scanner files or in
  `include_parser.rs`. Listed as N1.
- **Locks.** On the lending thread a miss holds `skyframe_lookups` and `discovery` across
  `env.get_values_and_exceptions`, which in this engine can evaluate the dep on that thread.
  `skyframe_lookups` was held across it before the diff. While it runs, pool threads of the
  same scan wait on `skyframe_lookups`; they hold nothing the dep's evaluation needs. The
  drains and `missed_off_thread` take `discovery` alone, on the function's thread, outside a
  lookup; the recut's memo write takes `skyframe_lookups` alone. I found no order `discovery`
  then `skyframe_lookups`, and no path that takes either lock twice on one thread. Java holds
  `envMonitor` across a `getValue` that never computes (`:74-103`); the longer hold is the
  engine's, not this diff's.
- **Against Java's discovery block** (`ActionExecutionFunction.java:735-760`): the
  `check_state!` at `out/action_execution_function.rs:899-903` is Java's `:750-754` for the
  case where Java's `valuesMissing()` is true; the second pass stands for Java's
  `return null` at `:755` and the restart. Each pass posts the scanning events again, as each
  Java run does. `prepareInputDiscovery` is not repeated, as in Java (`:738-741`).

The ruling of 01:27, point (3), is sound in its shape. As first cut it stated its one
difference too narrowly (R1) and missed one error arm (R2); the recut has both.

### F2

- The SAFETY comment now states both preconditions and the check
  (`new/legacy_include_scanner.rs:1162-1187`); the doc of `await_no_remaining_tasks` repeats
  the executor precondition (`new/abstract_queue_visitor.rs:611-626`).
- The check: the guard holds the only `Weak`; after the wait it reads `strong_count()` and
  aborts if it is not zero (`:726-737`). A count of zero means the state is gone, so no
  clone can appear between the read and the return. The frame's own handle is dropped before
  the guard on return (`:1200-1201`) and on unwind (it is declared after the guard). A
  reference copied out of the state is not seen by the count; that is the second
  precondition, and it is stated.
- For the four pools of `IncludeScanningModule.java:326-351` as ported
  (`new/mod.rs:149-176`): the argument of the first report stands, and I3 confirms the claim
  about `thread_pool_executor.rs:695-699`. With F3 wired, the reuse pool is now shut down
  with `shutdownNow` at the end of the phase. Its queue is a `SynchronousQueue`, so no
  queued task is dropped with its count up, and a later `execute` goes to the caller-runs
  handler.
- The new test `blaze_only_a_task_is_dropped_before_it_stops_counting` pins the four cases
  on a direct executor. Its expectation is the protocol the SAFETY comment needs, not an
  output of Blaze.
- The abort is acceptable as a guard. Java has no such case: a kept or late task holds its
  objects by reference and runs on; the provider's `env = null` (`:82-94`) exists for exactly
  that. So the abort is a Blaze-only end of the server where Java would continue. It cannot
  be reached with the four pools, and the other choice is a read of freed memory. It should
  be a DEVIATION row (N2).

### F3

- Java: `shutdown()` (`ExecutionTool.java:243-247`) is called in the `finally` of
  `buildTargetsWithoutMergedAnalysisExecution` when the tool is not null
  (`BuildTool.java:587-590`). `unconditionalExecutionPhaseFinalizations` (`:592-597` for the
  loop) is called from the `finally` of `buildTargetsWithMergedAnalysisExecution`
  (`BuildTool.java:673`) and from the `finally` of `executeBuild` (`ExecutionTool.java:483`),
  whose `try` opens at `:430`, after the `ExecutionStartingEvent` at `:416`.
- build.rs: call (A) runs when the tool exists and the build is merged or the start event
  was seen (`new/build.rs:1117-1135`); call (B) when the tool exists and the build is not
  merged (`:1142-1153`). Both are in straight-line code after `process_request` returns its
  exit code (`:1056`), so every returning path reaches them. `get_execution()` is set when
  the executor is made, and its `prepared` is the one the listener was added to
  (`new/execution_phase.rs:350`).
- cquery.rs and aquery.rs: the tool is stored only when construction did not fail
  (`new/cquery.rs:449-460`), and `shutdown()` runs first in `stop_request`
  (`new/cquery.rs:161-166`, `new/aquery.rs:153-158`).
- The manager's method matches `IncludeScanningModule.java:315-322` (`new/mod.rs:184-193`).

The three choices:

1. **Shutdown at `stop_request` for cquery and aquery.** Java's `finally` runs when
   `buildTargetsWithoutMergedAnalysisExecution` returns, before `stopRequest`
   (`BuildTool.java:1155`). Nothing between the two reads the listeners. Accepted; an
   order-only difference.
2. **The start event read from the MetricsCollector.** It is the condition Java's caller
   has. Without the collector, call (A) is skipped on the path without Skymeld; call (B)
   then runs the same loop over the same listeners, and the one listener at the pin is
   idempotent (`:315-322`). No effect today. Listed as N3.
3. **Both loops beside the event post, after Skyfocus.** Java runs them before
   `BuildTool.java:423-430`. The PORT note says so and gives the reason. Order-only.

## Step A: everything else

- F4: the first task sets `started` and the test waits for it before the panicking task
  (`new/legacy_include_scanner.rs:1677-1684`).
- F5: `VirtualThreadFactory::with_counter("Include scanner ", 0)` (`new/mod.rs:156`); the
  factory exists (tree `thread_per_task_executor.rs:69`).
- F6: the test asserts the literal file list and, without the shuffle, the literal visit
  order (`:1504-1518`). The order is derived from `LegacyIncludeScanner.java:833-839` by
  hand, and the doc says how. I followed the derivation with the five files and agree.
- F7: the PORT note is at the cache lookup (`:895-899`) and matches Java `:786-817`.
- F8: the comment gives the real reason and the skip line it points to exists (tree
  `blaze_exec/src/exec/action_execution_context.rs:101`). Java `:858-859`, `:954-955`.
- F9: the note names the function, its three lines and the two task kinds. The three lines
  are where the tree builds the two kinds (`include_parser.rs:392`, `:415`, `:443`).
- F10: both notes are corrected. One cite is off by two lines (N4).
- F11: `:897-899` and `:665` are right.
- F12: one `executorCreated` marker is left (`new/mod.rs:229`); `use_async_execution` has
  its marker on a function (`:264`).
- F13: the 50 ms start from a `Drop` probe declared after the guard; the new catastrophe
  test fails if the guard in `process_async` is removed (its first task runs 300 ms late and
  is then stopped by `blockNewActions`, so the guard is what waits).
- F14: the test covers the four branches. Thread names follow
  `IncludeScanningModule.java:332`, `:343` and `ExecutorUtil.java:114`.
- New markers: `ExecutorLifecycleListener.executionPhaseEnding` at `:55` and
  `ExecutionTool.shutdown` at `:243`, each once, on the declaring line. In step B the
  `tryLookup` marker is on one function only. No new `unported!`, `unimplemented!` or `todo!`
  in either step.
- Tests whose expectation comes from Blaze: none found. Every new test is named
  `blaze_only_`, and derives its expectation from Java lines or from the count protocol.

## Listed, not blocking

- **N1 (S4).** A lookup on the function's thread inside a context call is recorded as an
  off-thread miss (see F1 in depth). Safe; none found today. A sentence at the `None` arm
  would say so.
- **N2 (S2, masked).** The abort in `AwaitTasksOnExit::drop` has no row. It writes one line
  to stderr and ends the server; no bug report. Add a DEVIATION row.
- **N3 (S4).** Call (A)'s dependence on the MetricsCollector, as described under choice 2.
- **N4 (S4).** `new/cpp_compile_action.rs:1858-1862` cites `CppCompileAction.java:590-594`;
  the branch is `:592-595`.
- **N5 (S4).** An interrupted tool construction returns without setting
  `execution_tool_failed` (`new/build.rs:1851`), so both loops run where Java's tool is null.
  The listener's pool does not exist then and the call does nothing. The existing event post
  has the same condition; not introduced here.
- **N6 (S3).** Three paths have no test and are marked: the function's loop with an
  off-thread miss (exec-6's row 54), the lost-inputs arm of R2 (row 55), and a listener
  reached end to end (test-port's row 14). Rows 54 and 55 need step A's pool; they should be
  closed soon after it lands, since they are the only run of the loop.
- **N7 (timing only).** With keep_going, a failed discovery now evaluates the deferred dep
  before it throws; Java throws with the dep enqueued.
- **N8 (text).** The DEVIATION sentence at `request_through_discovery_env` names only the
  value that became done between the two Java calls. The key the environment already holds
  is the same difference (Java uses the value, here one more pass); row 53 should name both.
- **N9 (order of landing).** The re-cut report assumes step A lands first; the task says
  step B first. The files are disjoint, so the sums do not depend on it. The behaviour does:
  step A without step B's recut is the first report's F1. Step A must not land before
  `f214516d` has landed.

## Verdict

**PASS**, bound to:

- step A's added and removed lines: `step3.diff`
  `d67793438d954a4d7c4dea1155212034cd9a3c02af7b7926e40e00772d0d132e` as given, and its
  rebased copy `330ffce668f83f2d…`;
- step B's recut: `f1.diff`
  `f214516d77a7db537649d12b737c94f8f1e10d8da6181c96a73c4b9fce097220`.

Not covered by this PASS: step B as first given, `f1.diff`
`bcd3b4bb6128bc36b770c34c56124535cf775e343bc99aca5236510a6953f458`. It is a STOP on R1 (S1,
the second-pass loop has no bound for a key the environment already holds) and R2 (S1, a
lost-inputs failure without keep_going leaves the deferred dep before a null return). It
must not run.

Conditions of the PASS: step B's recut lands before step A (N9); I3's read of the recut's
two engine-call hunks is its own gate and was not available to me; nothing has been run.

PASS
