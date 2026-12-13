# Engine review, re-check 1 of `2026-12-13-engine-diff-57i.md` (checkpoint 57j)

Reviewer: engine reviewer (the role that wrote the 57i report). Read-only: no Cargo, no builds, no
test runs, no subagents. No probe was run: `root-guard-f16ce89` was `active` at every check
(12:43 to 12:49 MST, 2026-12-13, from `date`).

Commit read: `f16ce89e` (code in its parent `e9959782`), diff from `b6d5c8b2`. Rust lines are of
`f16ce89e`. Java paths are relative to `src/main/java/com/google/devtools/build/` at the pin. JDK
statements are read from the JDK 25.0.1 extract (`~/.cache/blaze/work/jdk-skew-audit/25.0.1`); the
oracle runs 25.0.2.

**Verdict: STOP at `f16ce89e`.** Blocking: N1 and N2. Both are from reading, not from a run; each
names the probe that would show it wrong.

## State of the 57i findings

| Finding | State at `f16ce89e` |
|---|---|
| F1 (S1) more than `--jobs` actions at once | The count is repaired. The repair brings N1. |
| F2 (S1) batch order at one thread | Repaired for one pool. The many-pool case is N2. |
| F3 (S2) expectation taken from Blaze | Repaired. |
| F4 (S2) no test sees F1 | Repaired for the count. No test sees N1. |
| F5, F8 to F12 | Open (staged by the owner, not in this commit; not re-derived). |
| F6, F7 (S3) | Open as marked; not re-read. |

## Question 1: the meter (F1, F4)

What holds:

- `crates/blaze_sky_exec/src/action_concurrency_meter.rs` follows `lib/actions/ActionConcurrencyMeter.java:90-187`
  line for line (constructor checks, `stop`, `acquireUninterruptibly`, `release`).
- With min equal to max the queue branch cannot run on either side: `activeAction` only counts
  holders of the semaphore.
- The meter is made in `prepare_for_execution` with min = max = `--jobs`
  (`skyframe_action_executor.rs:907`, `:950-959`; `lib/skyframe/SkyframeActionExecutor.java:372-379`).
  The only production constructor sets it from `config.jobs`
  (`crates/blaze_buildtool/src/buildtool/execution_tool.rs:1093`).
- It is acquired at Java's place, after the input checks and before the start time
  (`action_execution_function.rs:552-553`; `lib/skyframe/ActionExecutionFunction.java:340`).
- It is released by a drop guard on every way out (`:557`, `:604`, the guard at `:1806-1812`): a value, a
  cache hit, an error, an interrupt, `RestartNode`, a panic, and after `handle_lost_inputs`, as
  Java's `finally` at `:366-368`.
- An action that is not executed (cache hit, `--check_up_to_date`) takes a permit, as in Java.
- The acquire is a plain wait that keeps the pool slot; no `managed_block`.
- The two skip lines and the comment that said the evaluator bounds the actions are gone.
- The not-ported row for `handleNotification` holds: only a meter with min below max registers
  the listener (`ActionConcurrencyMeter.java:110-116`), only `--experimental_async_execution`
  makes one (`SkyframeActionExecutor.java:374-377`), and that option is an error (row of
  2026-12-12). `ActionConcurrencyMeter::new` fails loudly for min below max.
- F4: `tests/action_concurrency_meter_test.rs` runs eight blocking actions as roots at
  parallelism 8 with `--jobs=2` and asserts a peak of at most 2. Without the meter the eight run
  together, so the test fails. It is not on a merged executor, but the bound it sees does not
  depend on the pool.

### N1 (S1, blocking; from reading, not run): a permit is held while the function waits for a dependency

- Java never holds a permit while it waits. A request inside the block that finds a value
  missing makes `checkCacheAndExecuteIfNeeded` return null; the `finally` releases the permit;
  the restarted function takes a new one (`ActionExecutionFunction.java:340-368`).
- Blaze's function does not restart. A request waits, and the requester evaluates the missing
  key itself or waits for its task (`crates/blaze_skyframe/src/evaluator.rs:5251`,
  `:5389-5394`). The permit stays held all that time.
- Requests made inside the block:
  - unknown discovered inputs before execution: `add_discovered_inputs`
    (`action_execution_function.rs:880`, request at `:968-970`; Java
    `ActionExecutionFunction.java:859-860`);
  - the generating actions of used header modules during discovery
    (`crates/blaze_sky_exec/src/discovery_env.rs:105-118`; Java
    `lib/rules/cpp/CppCompileAction.java:2074-2087`);
  - the wait of a shared action for its primary (`skyframe_action_executor.rs:1850`, `:1875`;
    Java depends on a future and returns null, `lib/skyframe/ActionExecutionState.java:86`).
- When the missing key is an action that has not run, that action needs a second permit.
- An input that shows it: C++20 modules (`--experimental_cpp_modules`, a toolchain with the
  `cpp_modules` feature), a `cc_library` with a module interface `m.cppm` and a source `use.cc`
  that imports it, `build --jobs=1`.
  - The module files are not mandatory inputs and not scheduling dependencies
    (`lib/rules/cpp/CppCompileActionBuilder.java:391-397`, `CppCompileAction.java:1300-1302`).
    `discoverInputs` adds the used ones (`CppCompileAction.java:689-699`,
    `crates/blaze_rules/src/cpp/cpp_compile_action.rs:2763-2775`).
  - When the compile of `use.cc` starts before the `.pcm` is built, Java returns null and
    releases. Blaze evaluates the `.pcm` action on the same thread, which waits in
    `acquire_uninterruptibly` for the permit it holds itself. The build hangs, and the wait
    ignores an interrupt.
  - At `--jobs=N` the same hang needs N importers to take the permits before the module's
    compile does. Below that, fewer than `--jobs` actions run where Java runs `--jobs`.
- Before the meter (57i) this path waited without a permit and did not hang.
- No test sees it: the new test's actions request nothing.
- Fix expected: give the permit back for the time of any wait inside the block and take it again
  after, which is Java's sequence (release on the null return, acquire on the restart). That
  covers the three requests above.
- To show this finding wrong: that build at `--jobs=1` on the commit's binary, finishing.

## Question 2: the batch order (F2, F3)

What holds:

- `eval_batch` now hands every pending key to a task and the requester takes the slots no task
  has started from the last to the first (`evaluator.rs:5303`, `:5389-5393`). With one pool and
  one thread the order is `cn, ..., c1`, Java's (`lib/concurrent/NamedForkJoinPool.java:35-39`,
  `asyncMode` false; JDK 25.0.1 `ForkJoinPool.java:2920-2925`, "locally stack-based mode").
- The owner's probe on a binary with step F
  (`~/.cache/blaze/work/i3/stage0a/f2/probe-after.txt`) has the oracle's order line in each of
  the six first-error blocks (`leaf5, t5, leaf4`; `p5 ... p1`). The same blocks at 57i
  (`probe-b6d5c8b.txt`) start with `leaf1, t1` and `p1`. The order line itself tells the two
  orders apart, so the leaf1 case I asked for is not needed.
- F3: `executor_wiring_test.rs:112` expects `[4, 3, 2, 1, 0]`, grounded in the Java and JDK
  lines above and the oracle probe. Accepted.
- `engine_test.rs:90`, request order changed to `[other, mid]`: accepted. The test is Blaze's
  own. Its expectations are Java's error bubbling and do not depend on the request order. With
  `[mid, other]` at one thread Java pops `other` first, and `other` spins until an interrupt
  that nothing sends, so the hang was the test's fault and is Java's behaviour too.
- Many threads: other workers start the tasks from the first key, as the JDK's thieves do. The
  requester still never waits for a task that has not started, and its wait gives the slot back.
  Step F itself adds no way to deadlock and no wait that holds a pool thread. The meter's wait
  holds the slot, as Java's does; its fault is N1.

Notes:

- The tool at the commit still names the old binary (`scripts/skyframe/fork-order-probe:58`,
  `blaze-7a01607`); the probe file is from a binary built outside it.
- `probe-after.txt` holds only the first-error cases; I did not see the events cases rerun.

## Question 4: fix4 (keys routed to their own pool, the requester waiting)

The owner's position is that only thread names and each pool's share differ and that no output
depends on it. I do not agree.

### N2 (S1, blocking; from reading, not run): with one execution thread the order of actions is not Java's

- Java, merged evaluation: every execution-phase key goes to the execution pool
  (`skyframe/NodeEntryVisitor.java:243-259`). At `--jobs=1` that pool has one worker. It pops
  its own forks last in, first out, so one top-level target gives one fixed order of actions.
- Blaze at this commit:
  - `BuildDriverFunction` asks for its completion key alone
    (`crates/blaze_sky_exec/src/build_driver_function.rs:539`), so a regular-pool thread
    computes it inline (`evaluator.rs:5251`);
  - that thread then takes each batch below from its last key, while the tasks it handed to the
    execution pool start from the first key (`evaluator.rs:5389-5393`).
- So at `--jobs=1` at least two threads walk the execution keys from both ends. The meter lets
  one action run at a time, but which action is next is a race, and it is not Java's order.
- An input that shows it: `genrule(name = "top", srcs = [":g1", ":g2", ":g3", ":g4"], ...)`,
  each `gN` a genrule that prints to stderr, `build --jobs=1 -s //:top`, several runs. By the
  code the oracle runs g4, g3, g2, g1; Blaze runs g4 and g1 first in either order. With two
  failing `gN` and no `--keep_going`, the reported failure can differ.
- This is the class of F2 and of the stage's own stop rule (a one-thread case that differs from
  the oracle). The 57i report did not name it; it named only the count.
- Second observable, from root's note (the owner's reading, not probed): the lanes of
  `command.profile.gz`. Java puts every action event on a `skyframe-evaluator-execution-N` lane;
  Blaze puts part of them on `skyframe-evaluator-N` lanes. The referee does not compare the
  profile. Alone that would be S2.
- Fix expected: fix4, or any routing that leaves execution-phase keys to execution-pool threads
  when the requester is on another pool.
- To show this finding wrong: that probe on both sides with equal orders in every run.

## Question 5: secondary files

No fault found in what I read:

- `completion_function.rs`, `build_driver_function.rs`, `analysis_seam.rs`,
  `crates/blaze_sky_top/src/execution_seam.rs`: the package and configuration request is one
  group at Java's points (`lib/skyframe/ConfiguredTargetAndData.java:133-168`,
  `TargetCompletor.java:74-113`, `BuildDriverFunction.java:246-251`).
- `completion_dep_groups_test.rs`: its expected groups are the oracle's `dump --skyframe=deps`.
- `execution_phase.rs`: two parameters passed on; nothing to judge against the engine.
- `rewinding_test.rs`: two ignores removed; bodies not read.

## New findings by severity

- S1: N1, N2 (both blocking).
- S2: none beyond the profile lanes under N2.
- S3: none.
- S4:
  - the doc comment of `eval_batch` still says the thread evaluates the first pending key itself
    (`evaluator.rs:5267-5269`);
  - `SkyframeActionExecutor::new` takes `--jobs` at its default `auto`
    (`skyframe_action_executor.rs:775-782`); its callers are tests.

## Not read

- The bodies of `rewinding_test.rs` and the barrier test.
- The measure files under `~/.cache/blaze/work/i3/stage0a/measure/`.
- `evaluator.rs` outside `eval_keys` and `eval_batch`.
- The low rows F5 to F12 and the pool file's header.
- The guard's result (still running at 12:49).
- Nothing was run.
