# Review: engine and execution, checkpoint 57q

Role: engine and execution reviewer (Fable 5.2, read-only). Commit read: `e7fac18c`.
Written 2026-12-22, 21:35 (from `date` at 21:32; not re-read after).

Ranges read:

- Engine: `git diff 7104aa9a~1 e7fac18c -- crates/blaze_skyframe crates/blaze_util/src/concurrent`
  (steps 0b-1a, 0b-1b, 0b-1c and the N-29 mark).
- Execution: `git diff d8173047 e7fac18c -- crates/blaze_exec crates/blaze_sky_exec
  crates/blaze_buildtool crates/blaze_buildtool_testing crates/blaze_remote`.

Nothing was run: no Cargo, no oracle, no Blaze. Every statement below is by reading the Rust at
`e7fac18c` against the Java at the pin, the plan (`docs/skyframe-restart-r9.md`, `-r10.md`,
`-r11.md`), the owner's notes (`~/.cache/blaze/work/i3/0b1c/DESIGN.md`, `0b1d/DESIGN.md`) and
root's rulings of 2026-12-22 in `docs/decisions.md`. Test results quoted are the owners', not mine.

## Verdict in short

**PASS**, bound to `e7fac18c`. The gate holds: no product evaluation enters the restartable mode,
and with the mode off I found no line of the range that changes what a product evaluation does.
Inside the mode I found three things that are wrong without a marker (two one-thread orders and
one hang); they cannot be reached from the product, so I rank them S2 and do not block on them,
but they are due in step 0b-1d or at the state 4 step, before any call of
`EvaluatorBuilder::restartable` lands outside the crate's tests.

## Counts

| Rank | Count | Findings |
|---|---|---|
| S1 | 0 | |
| S2 | 4 | A-1, A-2, A-3 (restartable mode only), A-4 (product path, older than the range) |
| S3 | 1 | A-5 |
| S4 | 7 | A-6 to A-9, B-1 to B-3 |

Open from the review of 57p and not counted again: F-3, F-5, F-6, F-10 to F-14 (Part B).

## Part A, engine

### 1. The gate

**It holds.**

- `.restartable(` has one caller in the tree at `e7fac18c`:
  `crates/blaze_skyframe/src/tests/restartable_test.rs:157` (my grep over `crates/`). The other
  hits for the word are `blaze_vfs`'s `EINTR` retry helper and one comment in
  `blaze_sky_exec/src/action_execution_permit.rs:24`.
- The mode has one switch: the set `Evaluator.restartable` (evaluator.rs:694), filled only by
  `EvaluatorBuilder::restartable` (:793) and copied at the two build sites (:879, :979). No
  environment variable, feature or option reads into it.
- `Evaluator::is_restartable` (:1839) is false for every key when the set is empty, and every
  branch of the mode is behind it or behind `self.ev.restartable.is_empty()`.
- The new `testing` feature of `blaze_skyframe` (Cargo.toml) only compiles
  `delete_matching_for_testing` (evaluator.rs:1542). It is turned on by `blaze_sky_top`'s own
  `testing` feature, which only dev-dependencies and the two `*_testing` crates ask for. It does
  not touch the mode.

**Lines a product evaluation (mode off) now executes differently.** I found these; none changes
behaviour:

| Where (`e7fac18c`) | What runs now | Judgement |
|---|---|---|
| evaluator.rs:6585 `signal_parents_and_enqueue_if_ready` | for each parent a signal made ready, `parked_tickets.lock().remove(parent)`; the map is always empty with the mode off | no behaviour change; one evaluation-wide lock on the commit path that Java (ParallelEvaluatorContext.java:120-127) does not have, see A-6 |
| evaluator.rs:4228-4235, :4243 `compute_on_fresh_thread` | the `waits` lock, a key clone and a thread-local set per fresh thread, not behind the mode check | no behaviour change, see A-6 |
| evaluator.rs:4478 `compute_claimed` | a thread-local `take()`; always `None` with the mode off | none |
| evaluator.rs:2839 `wait_for_tasks` | `state1_parks.lock().is_empty()` at each wake of the wait; always empty | none |
| evaluator.rs `count_task`, `task_ended` | `task_epoch` raised under the `outstanding` lock | none |
| evaluator.rs:2700, :3440, :5425, :5518, :5874, :5996, :7015, :7370 | `is_restartable(..)` conditions, false with the mode off; each old branch is the `else` | unchanged |
| `eval_dep` through `eval_dep_step(.., false)` | the same match, results wrapped in `DepStep::Requested` | unchanged |
| `register_done_deps` through `register_done_deps_noting_undone(..).0` | the same three returns | unchanged |
| environment.rs:1096 | the deferring branch partitions `undone` by `is_restartable`; all of it stays in `undone`, same order | unchanged |
| fork_join_pool.rs `begin_block` (:861), `end_block` (:958), `take`, `worker_exit` (:1457), `fork`, `execute` | the worker's identity comes from `STACK`, which `run_worker` sets next to `CURRENT_WORKER`; `st.parked` is empty and `stack.lent` is `None` without a park with the continue flag, so the counts and the take order are the old ones | unchanged on the normal path |
| fork_join_pool.rs `begin_block`, `worker_exit` | a thread start that fails: the counts are restored and the failure goes on (`begin_block`), or goes to the uncaught-exception handler (`worker_exit`) | changed on the crash path only, as the plan's N-33 and erratum 10 E4 say; not judged against the JDK source here |

`WorkerSlot::hold_as_worker`, `managed_block_parked` and `ResumeTicket::push_resume` have no
caller outside `park_for_outcomes` (evaluator.rs:3607), the signal loop's resume branch (:6589)
and the pool's own tests, so no product path parks with the continue flag at `e7fac18c`.

### 2. The four temporary sites

All four are inside the mode, fail loudly and carry a `// PORT:` line naming their end.

| Site | Line | PORT line names | Test that reaches it |
|---|---|---|---|
| state 4 cycle release | evaluator.rs:2889 (`report_state4_cycle`) | "the restart plan's state 4 step" (A-8) | `cycle_through_a_parked_blocking_frame_fails_loudly_until_state_4` (b1 -> r -> b1) |
| stallable key's task | :3792 (`submit_node_task`) | stage 5 | none; the ruling asked for none, and no test key is both stallable and restartable |
| dirty node, CheckDependencies | :3887 (`evaluate_restartable`) | stage 0b-2 | none; the ruling asked for none |
| N-29 | :4480 (`compute_claimed`) | stage 0b-1d | `inline_commit_enqueueing_a_restartable_parent_behind_its_inline_parent_fails_loudly_until_0b_1d` |

`grep 'unported!('` over `crates/` at `e7fac18c` gives these four and nothing else in code.

**Is anything else in the mode wrong without a marker? Yes: A-1, A-2, A-3. And one path is
marked with the wrong tool: A-5.**

**A-1 (S2). A resume pushed behind the inline parent's place is not marked (the plan's erratum 10
E3 case, reachable today through a mixed batch).**
evaluator.rs:6565-6591. The N-29 mark is set only in the branch that enqueues a restartable
parent (:6565-6580). The branch below it (:6585-6590) pushes the resume of a parked blocking
parent and sets no mark, so the stack returns into the inline parent first, where Java pops the
later push first.

One-thread example, derived by hand: `P`(R) batch `[u(R), Z(B), A(B)]`; `A` asks for `B`(B);
`B` asks for `c`(R); `c` asks for `u`; `Z` batch `[r(R), B]`. `Z` gets a ticket at `e7fac18c`
because its batch holds a restartable key (`eval_restartable_batch`, :3664). `B`'s commit
signals `A` (inline parent, ready), then `Z` (ready, ticket: resume pushed).

- Java (ParallelEvaluatorContext.java:120-127, pushes `A` then `Z`, pops `Z` first):
  `P A B c Z r u c B Z A P`.
- Blaze at `e7fac18c`, by reading: `P A B c Z r u c B+ A+ Z+ P`.

No site, no note. Step 0b-1d's design covers E3 ("counts as a push after the placeholder"), and
its test 2 uses `Z [B]`, which gets a ticket only after N-31. Due in 0b-1d: either a test with
the mixed batch above, or, until d lands, the mark set in the resume branch too.

**A-2 (S2). A cycle with a second blocking node on it hangs; the state 4 site does not see it.**
evaluator.rs:2859-2871 and :6679 on. `quiescent_with_state1_parks` asks that every counted task
is a state-1 park (`parks.len() == tasks`). In `B1`(B) -> `R`(R) -> `B2`(B) -> `B1`:

1. `B1` parks on `R` (state 1).
2. `R` runs, reads `B2` missing, and its registration enqueues `B2` as a claimed task
   (`schedule_child_under_lock`, :4160).
3. `B2`'s task asks for `B1`, which `B1`'s thread owns: `wait_for` (:6679). The wait graph finds
   no cycle, because `B1`'s thread has no entry in `waits.waiting` (a single-key state-1 park
   records none) and `R` between runs has no owner to walk through.
4. `B2`'s thread waits in `managed_block(false, ..)` for `B1`'s outcome. Two counted tasks, one
   state-1 park: the check is never true. `Run::park`'s stuck rule does nothing without a stall
   gate (:3036-3038).

Java reports the cycle at quiescence (ParallelEvaluator.java:553-566). By reading, Blaze hangs:
the evaluating thread polls in `wait_for_tasks` for ever. Root's ruling of 19:25 accepted the
site so that "no hang can happen"; this variant is outside it. I could not run it. Due: a test
for this graph now (under `within`), and either the check widened to count a `wait_for` on a
frame that is itself parked in state 1, or the case named at the state 4 step. Not reachable from
the product.

**A-3 (S2). N-28 is not marked: a blocking frame on a fresh thread past the inline depth.**
evaluator.rs:4249 still holds the slot with `WorkerSlot::hold`, so the fresh thread has no
`STACK`. In the mode its restartable child goes to the submissions (`current_push_target` gives
`None`), behind every earlier submission, and its park records no deque and gets an inert ticket
(`managed_block_parked`, fork_join_pool.rs:779-790). The plan says this is the wrong order at one
thread (r9 :919-947: the child would go behind the next root). There is no site and no PORT line
for it at `e7fac18c`; `lib.rs`'s list "Not ported yet, each failing loudly" has four items and
this is a fifth that does not fail. 0b-1d's design has it (`hold_as_worker`, test 4). Due in
0b-1d; until then a line in the `lib.rs` list at least.

**A-5 (S3). A changed restartable node fails with a `check_state!`, not with `unported!`.**
evaluator.rs:4040-4048. The guard at :3882 catches only `CheckDependencies`. A node marked
changed is `NeedsRebuilding`, passes the guard, and runs with its last build's deps in
`old_deps` (`getAllRemainingDirtyDirectDeps`). When it returns `None` with new deps, the check
"a restartable node with old deps of an earlier evaluation" fails. It is loud, but it reads as a
broken invariant, and the comment above it ("A restartable node is not dirty in stage 0b-1") is
not true for a changed node. What it stands for is Java's split of the new deps by the old ones
and `handleKnownChildrenForDirtyNode` (AbstractParallelEvaluator.java:729-761), which is not
ported for the mode. By AGENTS.md that is an `unported!` with a PORT line naming 0b-2, and it is
a fifth temporary path beside the allowed four. Root decides whether it becomes a fifth site or
the dirty site's guard is widened to every node with last-build deps.

**Not settled by reading.** A blocking batch of blocking keys only is taken "as today" by the
plan (r9 :801-803): the requester takes its own slots last to first. If a slot's commit enqueues
a restartable parent while the requester is not yet ready (batch `[X, B]`, `B`'s commit makes
`R'` ready), Java's deque is `[X, R']` and pops `R'` first; the requester here would take `X`
first. I did not read `eval_batch`'s join far enough to be sure, and the plan's text accepts the
batch as it is. The owner should answer with a one-thread derivation or a test in 0b-1d.

### 3. States 1 and 8 (0b-1c)

Read: `eval_dep_step` (:3365), `park_for_outcomes` (:3593), `wait_for_state1_outcome` (:3636),
`eval_restartable_batch` (:3664), the signal loop (:6529), `lookup_or_defer`'s deferring branch
(environment.rs:1087-1139), `register_deferred_deps`'s check (:6854-6859, in the function at :6818), and the pool's
`managed_block_parked`, `begin_block`, `end_block`, `run_resume`, `push_resume`, `take_parked`,
`end_task_slot`, `worker_exit`.

What holds:

- **Where the resume is pushed.** At the parent's place in the reverse-dep loop, when
  `signal_dep` says the node is ready, as Java enqueues the parent
  (ParallelEvaluatorContext.java:125-126). None once the evaluation aborts, as
  `innerEnqueueEvaluation` drops the enqueue (NodeEntryVisitor.java:233-238).
- **Lock order.** Requester's node lock, then the pool's state (`begin_block`), then
  `parked_tickets`. The signal loop drops the parent's node lock before it takes
  `parked_tickets`, and drops that before `push_resume`. `state1_parks` is taken before any node
  lock, and `park_for_outcomes` holds no node lock when it inserts. The pool locks no node. I
  found no inversion. In the pool: state, then a ticket's state, a stack's `lent`, a deque; the
  one drop that takes the state's lock (`ResumeTask::drop`) is done outside it in `worker_exit`.
- **Lost wake-ups.** The ticket is recorded under the requester's node lock, taken before
  `begin_block`. A commit that signals the requester needs that lock, so it comes wholly before
  (then `has_unsignaled_deps()` is false if it was the last, no ticket is recorded, and the frame
  returns by the outcome and the wait for a slot) or wholly after (then it finds the ticket). A
  batch's keys are enqueued before the park, and a thief's early commit falls under the first
  case. A resume pushed on a ticket whose wait has ended does nothing (`push_resume` asks for
  `Waiting`), and `end_block` waits for a resume that is already queued, which a worker takes
  whatever the engine's abort state is. I found no path that loses a wake-up.
- **The 20 ms poll.** `wait_for_outcome_or_stop` (in_memory_graph.rs:692) checks the outcome,
  then the stop condition, under the node's lock; the condition reads two atomics and takes no
  lock. An abort gives `Aborted`, an interrupt gives `Interrupted` and sets `saw_interrupt`.
- **Panics.** `EndBlock` ends the block on unwind. A frame that panics on a lent slot gives the
  slot back in `end_task_slot` (the task's end or `run_worker`'s `slot_held` path). If
  `begin_block` itself fails, the closure is dropped with the requester's guard, so the node
  lock is released.
- **State 8.** A restartable dep of a deferring lookup goes to `eval_keys` and is never deferred;
  `register_deferred_deps` checks it.

Minor, no rank: a panic through `park_for_outcomes` leaves its entries in `state1_parks` and
`parked_tickets`. Harmless, because the evaluation is then crashing and the quiescence check
returns false once it aborts.

Not covered by a test in the range: a deferring lookup with both restartable and blocking undone
deps in one call. The frame then goes on by the wait for a slot (its node still has unsignalled
deferred deps, so no commit resumes it); I did not derive Java's order for it.

### 4. The tests in `restartable_test.rs`

The file has 17 tests: 10 of 0b-1b, 6 of 0b-1c, and the N-29 mark's. I derived the one-thread
order from the Java for 14 of them (`Evaluate.run` :762-771, `enqueueChild` :171-214, the signal
loop, roots submitted first in first out, the worker's own deque newest first). All 14 agree
with the expected logs, with one convention the header should state (A-9): a blocking node is
logged once where Java runs it again, and its continuation is `name+` only in the 0b-1c tests.

| Test | Java, derived | Expected in the test |
|---|---|---|
| chain a, b, c | a b c b a | same |
| batch p `[c1,c2,c3]` | p c3 c2 c1 p | same |
| p(R) over `[b1(B), b2(B)]`, b1 over b3 | p b2 b1 b3 b1 p | p b2 b1 b3 p (b1 blocking, once) |
| three restartable roots | r1 c1 r1 r2 c2 r2 r3 c3 r3 | same |
| alternating roots | x1 y1 x1 x2 y2 x2 x3 y3 x3 x4 y4 x4 | the same without the second x1 and x3 |
| dep error, no keep_going | p c, then p in bubbling | p c p, error "c" |
| throw with values missing, keep_going (:482-487) | p c p | same, error "p" |
| cycle a, b | a b, cycle `[a, b]` from the root | same |
| blocking p over c over s | p c s c p | p c s c p+ |
| case (b) | p b c b s2 s1 p | p b c b+ s2 s1 p |
| blocking batch `[c1,c2,c3]` | p c3 c2 c1 p | p c3 c2 c1 p+ |
| blocking batch `[r1(R), b1(B)]` | p b1 r1 p | p b1 r1 p+ |
| deferring batch `[c1,c2]` | p c2 c1 p | p c2 c1 p+ |
| N-29 graph | P R' A B c u2 R' u1 c B R' A P | the loud failure at B's commit, which is where the orders part |

Not derived (they assert no order): the dep another thread owns, more roots than threads, the
state 4 cycle (it asserts the loud failure).

### 5. The frame woken after an abort (owner's open item)

**A-4 (S2, product path, older than the range, not blocking).** A blocking frame whose wait ends
after the evaluation has failed goes on with its only run, where Java's parent is not run again
(the enqueue is dropped, NodeEntryVisitor.java:233-238, or the task returns unrun,
AbstractQueueVisitor.java:429-433).

The owner's reading holds, and I can say why more narrowly:

- The woken frame never sees the dep's result. `entry_seen_in_normal_evaluation`
  (evaluator.rs:5329) shows a dep that was not done when asked and is done after the abort as
  missing. So the function runs only from the request to its next `values_missing` check or its
  return.
- That stretch of code is what Java ran in the run that returned null, before the error. Blaze
  runs it once too, later. New requests made in it compute nothing (`compute_claimed_now`,
  :4504 on).
- It cannot commit: with a value missing a well-formed function returns `None`; an exception
  thrown eagerly is not the first error and is dropped (as AbstractParallelEvaluator.java:512-520).
  Events are stored and reported only at a commit. So no extra error text and no extra warning
  text.
- What a user can see: CPU time before the failed command returns, and anything that stretch
  sends straight to the reporter (a progress event or a post that is not stored for replay) now
  arrives after the first error instead of before it. That is an order difference in the output
  or the BEP stream, not extra content.

I did not find a product function that posts between a request and its missing check; that would
take a sweep, and the item is the owner's after 0b-2. At `e7fac18c` the difference is described
at :5316-5324; the PORT line at `wait_for` that the decisions entry of 21:20 mentions is in the
staged 0b-1d copy, not in this commit.

### 6. The nine renames

`fork_join_quiescing_executor_test.rs` (3) and `multi_executor_queue_visitor_test.rs` (6): the
diff changes only the nine `fn` lines, each to the Java name in snake_case with its `test`
prefix. No body, attribute or marker line changed. The names match
`ForkJoinQuiescingExecutorTest.java:34, :66, :98` and
`MultiExecutorQueueVisitorTest.java:32, :45, :58, :72, :89, :107`.

### S4, engine

- **A-6.** Product-path cost of the mode's bookkeeping: the evaluation-wide `parked_tickets` lock
  for every parent made ready (evaluator.rs:6585), and the ungated N-29 bookkeeping in
  `compute_on_fresh_thread` (:4228-4235). Both could sit behind `self.ev.restartable.is_empty()`
  as `inline_parent` does at :6537. 0b-1d's N-31 makes the first a real product path, so the
  three order probes should also show commit throughput.
- **A-7.** `EvaluatorBuilder::restartable` is `pub` in every build; the gate is a grep. A line in
  a gate script, or `#[doc(hidden)]` with the grep named in its PORT note, would make the rule
  hard to break by accident.
- **A-8.** The state 4 site's PORT line names "the restart plan's state 4 step", not a step
  number (the decisions entry counts it out at 0b-4). Its message says "a cycle through blocking
  frames parked on restartable nodes", and it also fires for a cycle among restartable nodes
  under one parked frame.
- **A-9.** The header of `restartable_test.rs` says the expected orders are Java's. For the
  0b-1b tests with blocking nodes they are Java's without the blocking nodes' second runs; say
  so.

## Part B, execution

Against `docs/reviews/2026-12-22-exec-remote-57p.md`.

**F-1, closed.** `--experimental_throttle_action_cache_check` is read:
`ExecutionToolConfig.throttle_action_cache_check` (execution_tool.rs:116) is set from
`CoreOptions` in `build.rs:563-566` and `cquery.rs:311-314`, and `create_execution` passes it on
(:1161). `new_cache_hit_semaphore` (skyframe_action_executor.rs:1041) gives `None` when it is
false, as SkyframeActionExecutor.java:368-371. `no_throttle_action_cache_check_makes_no_semaphore`
(cache_hit_semaphore_test.rs:456) covers it. The stale PORT note is gone. Outside my range:
`build.rs:566` falls back to `true` when the command has no `CoreOptions`, where Java would fail;
no build command is without them.

**F-2, closed.** No unbounded constructor is left: `ActionOutputDirectoryHelper::new` and its
`Default` are gone, and my grep finds only `from_spec` (:154) and `create_for_testing` (:191,
Java's `maximumSize=10000`, ActionOutputDirectoryHelper.java:62). The command's helper is
`CommandOutputDirectoryHelper::get` (made once, from `BuildRequestOptions
.directoryCreationCacheSpec`, as CommandEnvironment.java:1055-1062), created in
`command_environment.rs:377`, handed to the executor through `ExecutionToolConfig` (`build.rs:569`,
`cquery.rs:317`, execution_tool.rs:829 for ExecutionTool.java:917) and to the remote prefetcher
(`build_remote.rs:338`). The executor's helper now lives in `PreparedForExecution`, as Java sets
it in `prepareForExecution` (:331). `create_for_testing` in product source files is only behind
the test seam `SkyframeActionExecutor::new` / `ActionCacheSetup::disabled`, whose callers are a
`#[cfg(test)]` module and tests. The replay tool builds the helper from the option's default
spec and says so.

Oracle records, `~/.cache/blaze/work/exec-6/dcc-probe/rec/`: `post-exits.txt` has exit 37 on both
sides; `post-oracle.err` and `post-blaze.err` both carry `FATAL: bazel crashed due to an
internal error. Printing stack trace:` and `java.lang.IllegalStateException: maximumWeight
requires weigher` at lines 7 and 8. `exits.txt` has the three cases at exit 37 on one side. So
"compared on both sides for `maximumWeight=10`" in the row is exact, and the other two specs are
compared by exit code and by `from_spec`'s text only.

**The row in `docs/not-ported.md` (line 85): honest.** What it leaves out is expiry by time, weak
and soft references, statistics and Caffeine's choice of the entry to evict. The map only says
which directories are known to exist, so an entry that is missing costs a second look at the
directory and changes no output. One wording point, B-3 below.

**F-9, closed.** `KnownDirectories::insert` drops the oldest entry (`shift_remove_index(0)`, :65),
`remove` keeps the order (:71), and two tests check both. See B-1 for the cost.

**F-7 and F-8.** The markers I checked now cite the declaration line: BlazeExecutor.java:60,
ActionExecutionInactivityWatchdog.java:98, ActionOutputDirectoryHelper.java:53,
SkyframeActionExecutor.java:331, ExecutionTool.java:261 and :917, CoreOptions.java:1108. The
placement note for `TaskDeduplicator` is in, and the two `pendingToString` skip lines carry their
class names.

**`blaze_remote`.** The range changes only comments, markers and the helper constructor in test
code (`remote_external_overlay_file_system.rs:1460` is inside `mod tests`, :1389). No behaviour
change.

**Open, staged for the next checkpoint, not new:** F-3 (`set_future` on a cancelled future),
F-10 to F-14. Also still open as before: F-5, and F-6, whose PORT note stands at
skyframe_action_executor.rs:186-188. F-4 is in `blaze_util/src/concurrent.rs`, outside my
ranges; not checked.

**The drain before execution, `execution_tool.rs` side.** `prepare_for_execution_phase` (:717)
takes `drain_changed_files` and calls it only with `merged`, after `createBuilder` and before
`detect_modified_output_files` (:835-840), which is ExecutionTool.java:308-324. Without merged
analysis and execution it does not drain here, and the caller drains after its listeners
(:452); that caller is in `blaze_runtime` and is the other reviewer's.
`prepare_for_execution_with_action_cache` (:1059) passes an empty drain. The new test
`changed_files_message_order_test.rs` has one case per path; I read its head, not its body.

### S4, execution

- **B-1.** `shift_remove_index(0)` moves every entry of the map. Past the bound (100,000 by
  default) each new directory costs a move of the whole map. Only builds with more output
  directories than `maximumSize` pay it; a ring or a queue of keys beside the map would not.
- **B-2.** execution_tool.rs:839 still cites `ExecutionTool.java:305` for
  `detectModifiedOutputFiles`; the call is at :320 and the method's declaration at :261. The line
  is older than the range.
- **B-3.** The row says the other keys "keep entries that Caffeine could drop". Keeping is the
  direction that skips a second look at a directory, so it matters only if a known directory is
  removed without `invalidateTreeArtifactDirectoryCreation`, which the default spec is exposed to
  in Java as well. One clause saying that would make the row complete.

## Not read, or not settled by reading

- Nothing was run. A-1's Blaze order and A-2's hang are derived by hand from the code.
- The pool's new tests (`fork_join_pool_test.rs`, 800 lines) were not read; the pool's code was.
- The failure paths of a thread start (N-33) were read for the counts only, not against the JDK.
- `eval_batch`'s join against a restartable parent pushed by a slot's commit (section 2).
- A deferring lookup with restartable and blocking undone deps in one call (section 3).
- The plan itself was read only where a finding needed it (r9 :795-812, :915-975, :1076-1096).
- `blaze_runtime`'s side of both flags and of the drain was read only as far as the wiring lines
  cited above.
- `output_directory_helper_sharing_test.rs` and `changed_files_message_order_test.rs`: heads
  only.

## Verdict

**PASS**, bound to `e7fac18c`. S1 0, S2 4 (A-1, A-2, A-3 in the restartable mode; A-4 on the
product path and older than the range), S3 1 (A-5), S4 7. No blocking finding.

Conditions that go with the PASS, for root to hold the owner to:

1. A-1 and A-3 are closed by 0b-1d with a test each (the mixed-batch graph for A-1), or marked
   before then.
2. A-2 gets a test now and a fix or a named place in the state 4 step.
3. Root rules on A-5 (a fifth temporary site, or a wider guard at the dirty site).
4. No call of `EvaluatorBuilder::restartable` lands outside `blaze_skyframe`'s tests while any of
   A-1, A-2, A-3, A-5 or the four sites is open.
