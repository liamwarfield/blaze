# Review: engine item B, the stop's interrupt skips threads in a dependency wait

Reviewer (read-only, Fable 5.2). Read at 2026-12-24 03:34:03 MST (from `date`). Tree HEAD 71ef9454.
No Cargo was run and nothing of the staged change has run; every statement below is from reading.

## What was read

| File | sha256 (checked) |
|---|---|
| `~/.cache/blaze/work/i3/itemB/fix.diff` (240 lines) | 392cbea17d327e795ed58d99635e175097b386ad2be086881b1d994702f6c18d |
| `~/.cache/blaze/work/i3/itemB/fix/evaluator.rs` | 88afb61cd4c830a23f7f672c6b0e5b942e4bbb3187abc23ca069aa477ae9ce2b |
| `~/.cache/blaze/work/i3/itemB/fix/deferring_lookup_test.rs` | a1e62eed9fe7bf84fec76a3dd992c77744ba5e06b96f8ef3afea418e5e698d91 |
| `~/.cache/blaze/work/i3/answers/itemB-result-and-fix-2026-12-24.md` | 57caa635799df4504e2f8d9d787a22eed946dfa6ec25234e1e0f540f73fe5aec |
| `~/.cache/blaze/work/i3/itemB/instr2-lines.txt` | 0d1d88c1be387eda183073ee2ab72eade66751dd04c8f427ceacc334ce9eabc2 |

All five sums match. The diff's bases are the tree: `evaluator.rs` 37379cb5..., `deferring_lookup_test.rs`
5795ed73... (the tree's files have these sums now; `diff -u` of tree against staged gives the diff's 51 and
132 changed lines). Also read: the plan (`itemB/plan-2026-12-24.md`), `in_memory_graph.rs:636-746`,
`environment.rs:907-954` and `:1204-1225` (tree, equal to `itemB/orig`), `fork_join_pool.rs:1103-1252` and
`:1765-1810`, `configured_target_function.rs:140-229`, `action_execution_permit.rs:54-80`, and the Java
at the pin: `AbstractQueueVisitor.java:420-447, :593-650`, `NodeEntryVisitor.java:234-238`,
`ParallelEvaluator.java:290-400`, `AbstractParallelEvaluator.java:528-546`.

The trace agrees with the owner's account: the stop by thread 60 with job threads [60, 58, 61], the
configured target's `complete_deferred` on thread 58 ending `Err` at its post-fetch step, its resolve
`compute=Interrupted -> Aborted, awaits_deps=false`, and bubbling keeping only the outer aspect.

## Verdict in one line

PASS. The diff introduces no S1 or S2. One S2 that is on the tree today and that this diff narrows but
does not close (F-1) must be recorded as owed; it does not block this step.

## Q1. Liveness: can a skipped thread stay blocked?

No. No wait that records an entry in `WaitGraph::waiting` ends by a thread interrupt, before or after
the change: every one is a `parking_lot` condition wait or a thread join, and none reads the thread's
interrupt status (the only reads in `evaluator.rs` are `:1406` and `:1505`, outside the waits). So the
stop's interrupt never ended any of them; it only changed what the function did after the wait.

Every site that pushes to `waiting` (staged line numbers), and what ends it after a stop:

| # | Site | Blocks in | Ends by |
|---|---|---|---|
| 1 | `wait_for` `:7613`/`:7636`, pop `:7714` | `Node::wait_for_outcome_noting` (`in_memory_graph.rs:663`) | the node's outcome, or no owner, or the cycle release. Not by abort, not by interrupt. Then the wait for a pool slot (`managed_block`). |
| 2 | `eval_batch` `:8055`, pop `:8143` | `BatchGuard::join` `:2299` | every slot finished: by its evaluator returning, or by its task dropped unrun (`SlotTask::drop` -> `abort_slot`). |
| 3 | `eval_restartable_batch` `:4293`, pop `:4327` (the state-1 park, `park_for_outcomes` -> `wait_for_state1_outcome`) | `Node::wait_for_outcome_or_stop`, polled at 20 ms | the outcome, no owner (blocking dep), or its own stop condition: `aborting`, `ev.interrupted`, released. Ends by itself after a stop. |
| 4 | `compute_on_fresh_thread` `:4870`, pop `:4939` | `h.join()` of the child thread | the child's `compute_claimed` returning. The child is a job thread of its own. |
| 5 | `compute_in_pool` `:5031`, pop `:5065` | `HandOff::wait` | `Computed`, or `Dropped` when the executor drops the task. |

The deferred-request wait behind `complete_deferred` is `eval_registered_deps`: site 1 for one dep, site 2
for several, whose slots run `eval_registered_dep` (site 1, or an inline computation).

Waits with no entry (the stall gate, `return_to_inline_parent_by_resume`, `wait_for_signals_of_claim`,
slot waits, `depend_on_future`): their threads fail the test and are interrupted as before.

So after a stop a skipped thread's wait ends when the awaited node gets an outcome or loses its owner.
The owner is one of:
- the failing node's thread: it publishes after the stop (the stop is called in the commit, the outcome is
  published by `compute_claimed` after it returns);
- a thread running function code, or blocked in something that is not a dependency wait: it fails the
  test, is interrupted exactly as today, and ends as today;
- a thread itself in a dependency wait (the chain r -> p -> e): not interrupted, its wait ends by the
  same rule. The chain is finite (the wait graph has no cycle, `find_cycle`, or the cycle release ends it)
  and its last element is one of the two cases above. Then each frame reads its dep as missing
  (`entry_seen_in_normal_evaluation` `:6067`: not done when asked, `aborting` set -> `Aborted`), a request
  for a key not done computes nothing (`compute_claimed_now` `:5215`), and the function ends;
- a parked frame (site 3, or `wait_for` with `owner_parked`): its own wait ends by `aborting` within the
  20 ms poll (site 3) or by its dep's outcome (site 1), it continues by the wait for a slot, and publishes;
- a task not started: dropped (`abort_slot`, `HandedOff::Dropped`) or it finds `aborting` and returns.

**No wait's end depended on the stop's interrupt before this change.** What did depend on it is
interruptible function code after a wait. One such place now waits where it returned at once: the
configured target's post-fetch step (`acquire_semaphore_with_logging`, interruptible) now waits for a CPU
permit after the stop instead of failing on the interrupt. Its holders are functions that run (a blocked
request gives the permit back first, `environment.rs:928`, `:1204`), they end, and the same re-acquisition
happens in every run without a stop, so this is a bounded delay and no new deadlock. The action permit's
re-acquisition (`action_execution_permit.rs:58`) is uninterruptible already and is unchanged. See F-3.

## Q2. Is `blocked_in_dep_wait` the right test?

It is right for the decision it makes, but it is wider than "blocked now" (F-2). The windows:

| Window | Test | Thread runs | Consequence |
|---|---|---|---|
| after the entry's push, before the block (`wait_for`'s `park`; `eval_batch`'s task submission and `apply`) | true | engine code only | skipped; it then blocks and wakes by Q1's rule. Java: the function has returned null. Same. |
| `eval_batch` between its own inline slots | true | engine code | skipped. The next slot it takes computes nothing: `compute_claimed` pushes the frame under the `waits` lock, then `add_job`, then reads `aborting` (`:5085-5101`, `:5215`), and every caller of the stop sets `aborting` before it (`:2874`, `:5870`, `:6016`, `:6852`, `:7059`). If the sweep saw the frame, the thread is not skipped; if it did not, the function does not start. No function runs uninterrupted where Java's would have been interrupted. |
| `eval_batch` while an inline slot computes | false (a frame was pushed) | the dep's function | interrupted, as Java's worker running that dep. Right. But see F-1 for what the requesting frame reads afterwards. |
| inline dep blocked in its own wait (`[A, B]`, B waits) | true (B's entry, made at depth 2) | nothing | skipped. Right: in Java neither runs. |
| after the wake, before the pop (the wait for a slot, `unpark`) | true | engine code | skipped. The frame then reads the dep as missing because `aborting` is set. Java: the re-run the dep's signal enqueued was dropped unrun (NodeEntryVisitor.java:234-238) or returned unrun (AbstractQueueVisitor.java:429-433). Same. |
| after the pop, function code | false | function code | interrupted, as today (the owner's stated residual; see F-1 (c)). |
| sites 4 and 5 (the thread joins a child or a hand-off) | true | nothing | skipped. The child is its own job thread and is judged by its own state. Right. |
| a restartable function (`run_node_task`, pushes no frame) | false | function code | it records no wait, and a worker's `waiting` is removed at each task's end (`unregister_thread`), so `waiting` is empty. Interrupted. Right. |
| the stall gate, the inline-parent park (`return_to_inline_parent_by_resume`) | false unless a batch entry of that depth exists | nothing | interrupted, as today. For the park this keeps the fault (F-1 (b)). |
| a nested `Evaluator::evaluate` called by a function | false (the calling frame has no entry of its depth) | function code | interrupted, as today. |

A blocked thread that fails the test: only the ones in the last rows, whose waits record no entry.
No joins help-run tasks (`managed_block` only blocks), so no thread runs a function inside a recorded
wait without a frame push.

A stale entry: `compute_on_fresh_thread` rethrows the child's panic (`:4921`) before its pop (`:4939`).
That is on the tree, the evaluation is crashing then (`note_crash` sets `aborting`, no function starts),
and the task's end removes the entry. No consequence for this change.

## Q3. Java

True at the pin. `interruptInFlightTasks` (AbstractQueueVisitor.java:643-650) interrupts the threads in
`jobs`; a thread is in `jobs` only between `addJob` and `removeJob` of `WrappedRunnable.run` (:427,
:440-442), that is, while the function runs. A function that returned null is on no worker. Its re-run is
not enqueued once new evaluations are prevented (NodeEntryVisitor.java:234-238) or returns unrun
(:429-433). `cancelAllFutures` (:603) concerns `dependOnFuture`, not dependency requests. Bubbling takes
the first of `rdepsToBubbleUpTo` (ParallelEvaluator.java:342), which `commitAndGetParents` returned
(AbstractParallelEvaluator.java:537-542), with no filter on how the parent's run ended.

After the fix the woken frame reads the dep as missing, runs its code after the request (which is the code
Java's run executed after the null, there before the stop), returns null, ends `awaiting_deps(Aborted)`
and passes bubbling's filter. That matches.

Work Java never did after the stop: the post-fetch re-acquisition of the CPU permit, with its possible
INFO line "Spent N milliseconds waiting for lock acquisition" in the server log (F-3). I found no function
at the pin whose code after a missing dep blocks on something only an interrupt ends; such code would
now run without the stop's interrupt, which is delivered once (`jobs_stopped`). An external interrupt
still reaches it.

## Q4. The external-interrupt path and the locks

- `Evaluator::interrupt` (`:1279`) and the delivery in `wait_for_tasks` (`:3153`) pass `false`: the list is
  every job thread except the caller, unfiltered, as on the tree. Only `stop_in_flight_jobs` (`:2894`)
  passes `true`.
- Nothing clears an interrupt: the diff adds no call of `thread_interrupt::interrupted` and no
  `clear_interrupt`; a skipped thread was never interrupted.
- Locks: the `jobs` guard is a temporary of the `let` statement (`:2103-2109`) and is gone before `waits`
  is taken (`:2111`); `waits` is released before the interrupts are sent. Elsewhere `jobs` is taken alone
  (`add_job` `:2080`, `JobGuard::drop` `:2131`), and `compute_claimed` calls `add_job` after its `waits`
  block closes (`:5098`, `:5101`) and drops the job before the next one (`:5113`, `:5115`). The only nesting
  with `waits` is `waits` then a node's lock (`:5085-5092`). The stop's callers hold no node lock and not
  `waits` when they call it (`:5883`, `:6026`, `:6916` after `drop(failure)`, `:7067`, `note_crash`). No
  new lock order.

## Q5. The two tests

`blaze_only_a_parent_blocked_in_its_deferred_request_at_the_stop_is_the_first_bubbling_parent`
- It tests what its name says. `r` registers with `e` before `p` exists as a claim, so the order
  [r, p] holds in every interleaving.
- Deterministic: the only waits are positive polls (`await_condition`, 30 s bound). Both shapes of the
  batch are covered by the same condition: `p` on a worker (r's thread in the join, entry of depth 1), or
  `p` inline on r's thread (then both keys are owned by that thread and the test is true only once `p`
  waits on `e`). In both, nothing on r's thread can run function code between the condition and the stop.
- Bound: `within(60)`; each poll fails at 30 s, which crashes the evaluation. It cannot hold a step
  beyond 60 s.
- Red on the tree for the stated reason: the stop interrupts r's thread, nothing clears the flag,
  r's post-fetch step returns `Err`, `r` ends abandoned, bubbling takes `p`, `runs("p")` is 2. On the tree
  `r` is still bubbled through (from `p`), so `bubbled` and `runs("r") == 2` hold there too: the one
  assertion that tells the two apart is `runs("p") == 1`. That is enough.
- It cannot pass with the fault present: with r's thread interrupted, the helper's post-fetch step always
  reads it.

`blaze_only_an_external_interrupt_during_a_deferred_wait_still_ends_the_run_interrupted`
- Deterministic for the staged code: `Evaluator::interrupt` interrupts r's thread before `e` returns, so
  before `r` can wake. Bounded as above.
- It pins `Evaluator::interrupt`'s `false`. It does not pin the `false` at `:3153`: that delivery is
  20 ms later and the test is green whatever it passes (F-4).

Markers: the diff adds no `// Java:` line to the test file; the tests cite Java in doc prose. In
`evaluator.rs` the one marker stays directly on `interrupt_in_flight_tasks`.

## Findings

**F-1 (S2, on the tree today; narrowed, not closed, by this diff; not blocking).** The interrupt is a
property of the thread, and a thread carries several frames. When the stop rightly interrupts a thread for
its top frame, a lower frame of the same thread, which in Java had returned null, can read that interrupt
later and end abandoned, which is item B's fault again:
- (a) the requester computes a dep inline (`eval_batch` takes its own pool's untaken slots last to first,
  `:8136-8140`; a single request takes an unstarted claim) and that dep's function is running, not
  waiting, at the stop. For the traced case: the configured target's thread takes the outer aspect inline
  and the inner aspect fails while the outer one runs code. Java interrupts the outer aspect's worker
  only; the configured target is the first parent.
- (b) the stack parked in `return_to_inline_parent_by_resume` with no entry of its depth (a single
  inline request): interrupted while parked, though in Java that parent is not running.
- (c) the owner's stated residual: a frame between its wait's end and its post-fetch step.
  Java's counterpart, the re-run, is interrupted too if it runs, but still counts in Java's bubbling.

Change asked for (in a later step, not in this diff): record F-1 (a) to (c) as owed for the engine (the
owner's REMAINING list and root's record), and extend the PORT note on `interrupt_in_flight_tasks` by
one sentence: "Not covered: a thread interrupted for the frame on top keeps the interrupt when that frame
returns to its requester on the same thread, or while it is parked before that return; the requester's
code may read it." A red run of the sky_top judge whose trace shows the configured target and the outer
aspect on one thread is (a), not a failure of this fix.

**F-2 (S4).** `blocked_in_dep_wait`'s doc says "blocked in a dependency wait now"; the test is true
from the entry's push to its pop, which includes engine code before the block, between a batch's inline
slots, and after the wake (Q2). Change asked for: reword to "is inside a dependency wait (from the wait's
record to its removal) and no frame was pushed since", and add the file's usual line
"PORT: no Java counterpart (blocking engine, deleted in stage 7)."

**F-3 (S4, record only).** After the stop a skipped configured-target frame re-acquires its CPU permit
(waiting for one where the interrupted acquisition returned at once) and may write the INFO line about
the wait; Java does neither after the stop. I agree with the owner's choice not to skip the post-fetch
step in this diff. Change asked for: one line in `docs/decisions.md` by root when the step lands.

**F-4 (S3, owed tests).** (1) The plan's second test, the same case with a blocking request in `r`
(`get_values_and_exceptions` that waits, `environment.rs:1204-1225`) instead of the deferred one, was not
delivered; the cause is shared (sites 1 and 2). (2) Nothing pins `skip_dep_waits = false` at `:3153`.
Change asked for: add (1) in the next step that touches this file; for (2) a test is optional, a comment
at `:3153` saying why it is `false` is enough.

**F-5 (S4).** The owner's account cites `wait_for :7576-7605/:7677`; in the staged file the pushes are
at `:7613`/`:7636` and the pop at `:7714`. No change to code.

## Verdict

**PASS**, bound to `fix.diff` 392cbea17d327e795ed58d99635e175097b386ad2be086881b1d994702f6c18d and the
staged `evaluator.rs` 88afb61cd4c830a23f7f672c6b0e5b942e4bbb3187abc23ca069aa477ae9ce2b (with the staged
`deferring_lookup_test.rs` a1e62eed9fe7bf84fec76a3dd992c77744ba5e06b96f8ef3afea418e5e698d91). Nothing
has run: the first run's judges (the whole `blaze_skyframe` lib and the sky_top test) decide whether the
tests are green; this verdict is on the reading only.
