# Engine review, re-check 2 of `2026-12-13-engine-diff-57i.md` (checkpoint 57k)

Reviewer: engine reviewer (the role that wrote the 57i report and its re-check 1). Read-only: no
Cargo, no builds, no test runs, no subagents. No probe was run: `root-guard-af02230` was `active`
at 14:54, 14:55 and 14:57 MST (2026-12-13, from `date`; it was `inactive` at 14:48, before I had
read the code). I did not wait for it: the verdict does not depend on a probe of mine.

Commit read: `af022309` (code in its parent `2c8eca08`), diff from `f16ce89e` over
`crates/blaze_skyframe`, `crates/blaze_sky_exec`, `crates/blaze_util/src/concurrent`. Rust lines
are of `af022309`. Java paths are relative to `src/main/java/com/google/devtools/build/` at the
pin. JDK statements are read from the JDK 25.0.1 extract
(`~/.cache/blaze/work/jdk-skew-audit/25.0.1`); the oracle runs 25.0.2.

**Verdict: STOP at `af022309`.** Blocking: N2, the order part (an open S1; the owner and root say
so too). N1 is repaired. One new S2 (N3), not blocking.

## State of the earlier findings

| Finding | State at `af022309` |
|---|---|
| N1 (S1) permit held while the function waits | Repaired (by reading; the owner's tests see the fault). |
| N2 (S1) order of actions at one execution thread | Race and lanes repaired by fix5. Order still not the oracle's: open, blocking. |
| F1, F2 (one pool), F3, F4 | Repaired, as in re-check 1. |
| F5, F8 to F12 | Open as in re-check 1; not re-read (F12 has its comment now, `evaluator.rs:2284-2289`). |
| F6, F7 (S3) | Open as marked; not re-read. |
| S4 of re-check 1 | Both answered (`evaluator.rs:5489-5503`, `skyframe_action_executor.rs:774-782`). |

## 1. N1: the permit across waits

Repaired. What I checked:

- **Every wait for a Skyframe node inside the block goes through one environment.** The block is
  `action_execution_function.rs:556-606`. Its requests are `add_discovered_inputs` before and
  after execution (`:884`, `:922`, request at `:974`), the discovery requests
  (`discovery_env.rs:86`, `:116`, `:166`, `:233`; `skyframe_action_executor.rs:5186`, `:5468`,
  all on the environment lent at `:3068`), and whatever `handle_lost_inputs` asks. All use the `env` the
  informees are installed on (`:557`). The informees run around each request that blocks
  (`crates/blaze_skyframe/src/environment.rs:705/:727` for the deferred form, `:960/:980` for
  the others). No request in `blaze_sky_exec` reaches the evaluator another way.
- **The shared action's wait** gives the permit back and takes it again
  (`skyframe_action_executor.rs:1872-1890`), with the wait for a rewound primary inside the same
  window (`:1876`). Java: `lib/skyframe/ActionExecutionState.java:107-120`, then the `finally` at
  `lib/skyframe/ActionExecutionFunction.java:366-368` and the acquire at `:340` on the restart.
- **No other wait gives up the pool slot while the permit is held.** Every `managed_block` is in
  `evaluator.rs` (`:1746`, `:2714`, `:3095`, `:5202`), reached only through a request or before
  the function runs. So the case "permit holder waits for a slot, slot holder waits for the
  permit" cannot form.
- **Ways out.** The guard releases only a permit it holds (`action_execution_permit.rs:134-140`):
  value, error, `RestartNode`, lost inputs (after `handle_lost_inputs`, as Java), panic. A permit
  given back and not taken again (interrupt, panic in the dep) is not released twice.
- **Interrupt.** Once the wait for the permit has begun it is not interruptible, as
  `lib/actions/ActionConcurrencyMeter.java:135-138` and
  `lib/skyframe/SkyframeActionExecutor.java:692-696`. A thread already interrupted does not take
  it again and the request fails with `Interrupted` (`:114-120`): Java runs no restarted function
  then (`lib/concurrent/AbstractQueueVisitor.java:429`, `:489-492`). Accepted. Java tests the
  visitor's state, Blaze the thread's flag; I found no case where they differ in output.
- **Tests** (`tests/action_execution_permit_test.rs`). `:513`: the discovered input's action
  needs the only permit; without the repair the thread waits for itself. `:546`: the copy must
  not hold the permit while the primary's postprocessing asks for a late input; it counts only
  builds where the copy was seen waiting (3 of 20). `:608`: the permit count after a failing
  dep. Expectations are two facts of the Java (the build ends; at most `--jobs` actions run),
  not Blaze's output. The unit tests at `action_execution_permit.rs:182`, `:204` hold the
  interrupt rules above.
- **Probe.** None. I found no input that shows N1 on both sides with what the machine has: the
  two discovery requests need clang (modules, header modules); the shared wait needs two owners
  of one output and a timing at `--jobs=1`, which I did not build. N1's repair stands on the
  reading and the owner's negative controls.

S4: the shared path gives the permit back also when the primary is already done
(`skyframe_action_executor.rs:1872`; the check at `:1860` guards only the callback). Java returns
the value without a release (`ActionExecutionState.java:104-129`). The difference shows only on
an interrupted thread (Blaze: `Interrupted`; Java: the value). Expected: give back only when the
cell is empty.

## 2. N2: routing (fix5) and the order

**What fix5 repairs.**

- An execution-phase key asked for from a thread of another pool runs on the execution pool: one
  key by hand-off (`evaluator.rs:2992`, `foreign_pool` `:3025`, `compute_in_pool` `:3058`), a
  batch by leaving the slots to the tasks already handed to that pool (`:5623-5653`). Java:
  `skyframe/NodeEntryVisitor.java:243-259`.
- The race of re-check 1 (two threads walking one batch from both ends) is gone: the owner's
  probe has one order in ten of ten runs (`~/.cache/blaze/work/i3/measure/action-order-fix5.txt`).
- Action events are on the execution lane on both sides in that probe (clean case: 1 lane, 6
  events each). I did not find the "4 lanes, 90 events" figures of the brief in a file.
- A batch asked for by a regular thread runs first to last (`executor_wiring_test.rs:548`), as
  Java's submission from a thread outside the pool (`lib/concurrent/AbstractQueueVisitor.java:344`;
  JDK 25.0.1 `ForkJoinPool.java:2614-2626`). Accepted.

**What stays open (S1, blocking).** `genrule //:top` over `g1..g4`, `build --jobs=1 -s //:top`
(`scripts/skyframe/action-order-probe`):

| Case | Oracle (10 of 10) | Blaze with fix5 (10 of 10) |
|---|---|---|
| clean | g1, g2, g3, g4 | g4, g3, g2, g1 |
| g2 and g4 fail | runs g1, fails at g2, `ERROR` names `//:g2` | fails at g4, `ERROR` names `//:g4` |

- The evidence is the owner's, on a binary built from the tree with fix5
  (`i3/stage0a/measure/blaze-fix5`), not on `blaze-af02230`. By reading the commit gives the same:
  `top`'s function runs on the execution thread, so its batch is its own pool's and is taken last
  to first (`evaluator.rs:5646-5650`).
- A correction of re-check 1: I wrote there that the oracle would run g4, g3, g2, g1. It runs
  g1 first. The finding (the order is not Java's) held; my predicted order did not.
- Why the oracle differs, by reading (the owner's account, which the Java supports): the worker
  pops g4 first; each `gN` returns null on an input that is not done and registers as its
  reverse dep (g4, g3, g2, g1); when that input completes on the execution thread it enqueues
  the parents in that order (`skyframe/ParallelEvaluatorContext.java:120-127`,
  `skyframe/AbstractParallelEvaluator.java:193-196`), and the worker pops the last one, g1. The
  blocking engine has no such re-enqueue, so no routing change gives this order. Root's ruling
  (no imitation; restartable `ACTION_EXECUTION`) is the right fix.
- **For the gate at stage 5a.** The judge is that probe on the binary of the commit, both sides,
  ten runs: `judge order/clean: EQUAL` and `judge order/fail: EQUAL` (the `SUBCOMMAND` order,
  the stderr order, the labels in `ERROR` lines). Beside it the one-pool fork-order probe must
  stay equal, so the fix does not turn F2 round. The unit tests at `executor_wiring_test.rs:471`
  and `:618` expect last to first for keys that ask for nothing; that is Java's order for that
  graph and does not judge N2.
- S2 remainder, marked in the code (`evaluator.rs:3013-3024`): a regular or CPU-heavy key asked
  for from another pool is still computed by its requester, so its profile events are on the
  requester's lane and the CPU-heavy pool's bound is not Java's. The referee does not compare
  the profile. Staged (2, 3, 6).

### N3 (S2, new, from reading; not blocking): a batch slot left to another pool is lost if its task is dropped

- Before fix5 the requester took every slot no task had started, so a task the executor dropped
  without running cost nothing. Now a slot of an execution-phase key is left to its task
  (`evaluator.rs:5646-5653`), or taken and given to a counted task (`:5631-5639`), and the
  requester waits in `BatchGuard::join` (`:1741-1753`) with no way out.
- The task's closure holds no guard for its slot (`:5604-5609`, `:5634-5637`). If the executor
  drops it unrun, the slot is never finished and the requester waits for ever. The one-key path
  handles exactly this (`HandOffSender`, `:1803-1818`; `HandedOff::Dropped`, `:3103`).
- Masked today: the visitor drops a task only when it blocks new tasks
  (`AbstractQueueVisitor.java:429`), and during a run that needs a catastrophe in the executor
  (a refused task, a thread that cannot be started); the engine's own interrupt does not set the
  visitor's flag before the counted tasks have ended (`evaluator.rs:2302-2331`). Java ends such a
  build with the catastrophe; Blaze would hang.
- Expected: a drop guard on the slot's task that finishes the slot unevaluated or hands it back
  to the requester, as the one-key path does.
- To show it wrong: the place where a dropped batch task's slot is finished.

Not verified by reading: the wait-for graph and the park accounting across the hand-off
(`:3064-3098`). The owner's repeat rounds (50 of 50; rewinding 15 of 15 so far) speak for them;
timing is not judged.

## 3. Other changes

No fault found:

- `throwable.rs:84-108` (`try_clone`) and `abstract_queue_visitor.rs:70-98`: a kept throwable is
  thrown again as a copy at each later wait, as Java throws the same object
  (`AbstractQueueVisitor.java:264-265`, `:288-290`). `unported!` and `check_state!` panic with a
  `String`, which is copied.
- Class A sites; each named line excludes the case, and I checked the Rust callers at the commit:
  - `fork_join_pool.rs:268` `asyncMode` true: `lib/concurrent/NamedForkJoinPool.java:39` passes
    false; the only callers are `named_fork_join_pool.rs:32`, `:41` and `ForkJoinPool::new`.
  - `fork_join_pool.rs:410` fork outside a pool: `lib/concurrent/ForkJoinQuiescingExecutor.java:81-83`;
    the one caller checks the pool first (`fork_join_quiescing_executor.rs:135-141`).
  - `named_fork_join_pool.rs:67`: `NamedForkJoinPool.java:37` appends the only `%s`; callers pass
    constant names.
  - `thread_pool_executor.rs:101`, `:189`: `AbstractQueueVisitor.java:154-161` (equal sizes,
    `poolName + " %d"`); one caller, `abstract_queue_visitor.rs:256`.
  - `abstract_queue_visitor.rs:90`: holds while every payload that reaches a visitor is one
    `try_clone` copies; the comment says what reopens it.
- `tests/not_ported.rs`, `tests/in_memory_graph_test.rs`: the five removed stubs are tests of
  interned key identity (`InMemoryGraphTest.java:99`, `:122`), of exception class checks
  (`ParallelEvaluatorTest.java:2488`, `:2527`) and of a mock graph returned by a test hook
  (`MemoizingEvaluatorTest.java:186`). Each is in the `jvm` category as ruled.
  S4: `docs/not-ported.md:73-75` still says such a test keeps an ignored stub; the text or the
  stubs should agree.
- `executor.rs`, `thread_pool_executor.rs` otherwise: comments only.

## New findings by severity

- S1: none new. N2 (order part) stays open and blocks.
- S2: N3. The lane remainder under N2 is marked and staged.
- S3: none.
- S4: the shared path's give-back when the primary is done; the stub rule in
  `docs/not-ported.md:73-75`.

## Not read, not run

- Nothing was run (guard active). N2's state at `af022309` is the owner's probe on the fix5
  binary plus my reading of the commit.
- `executor_wiring_test.rs` and `action_execution_permit_test.rs`: structure and assertions,
  not every line of the fixtures.
- `evaluator.rs` outside the diff; the wait-for graph and park accounting of the hand-off.
- `wrap_crash` (the owner's S2 row), the timing files, the repeat-round logs, F5 to F12.
