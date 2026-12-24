Verdict: PASS

Bound to the staged step in `~/.cache/blaze/work/i3/r62/`, read and not run:

- r62.diff fe22c12b789573fc19583bfefdf06a1979cb44ab465e79a95303af2c35660100
- edit/evaluator.rs 1523ea08dba130cd1dfbf89910c697e672c7629b1d82d8093efe549df75d6ed7
- edit/environment.rs 5713ebf6523149cfb7fa675786b65be3f7554350e31d7200e502223e0dabfc88
- edit/deferring_lookup_test.rs e28da789e9ff6ef51eb782266d2ab540cf07333194ab8b7069122211594e03b2

All eight sums I hashed equal the ones in the task (orig/ f7fbfb63, 2c46c85e, 8924da52; run.sh
a24de608). The three orig/ files equal the working tree at HEAD b40bc07a plus its uncommitted
changes (hashed in the tree at review time). Nothing was compiled or run: this verdict is on the
text, and the held run and the step still have to show what the owner expects.

Reviewer: read-only review sub-agent (Fable 5.2), 2026-12-24. Line numbers are those of the
edit/ files; APE is AbstractParallelEvaluator.java at the pin.

# Review of row 62: registration order of a function's blocking request

## Findings

No S1. No blocking S2.

### S2 (not blocking; each needs a row or a line in the owner's list before the step lands)

**S2-1. The new path registers with the node the request read, where the old path and Java look
the node up at the registration.**
- Java gets the nodes at the registration: `createIfAbsentBatchAsync` for the new deps
  (APE:744-746) and `getBatch` with `checkNotNull` for the old ones (APE:754-759, :394-400).
- The old path did that: `eval_dep_step` looks the key up again (evaluator.rs:3955-3972), with
  Java's "Dirty parent had missing child" text for an old dep.
- The new path hands `nodes[i]` of the request to `register_deferred_deps`
  (environment.rs:1203-1209, evaluator.rs:8033), which locks `dep.node` as given
  (evaluator.rs:7849). A dep whose node left the graph between the read and the registration
  would be registered, claimed and computed on a node the graph no longer holds.
- `register_done_deps` has `graph_node_for_registration` for exactly this
  (evaluator.rs:6167-6213); the deferred registration has no such step.
- Masked today: the window is the same thread's next few statements plus `pre_fetch`, and a node
  only leaves the graph during an evaluation with `--heuristically_drop_nodes`. The deferred path
  has had the same gap, for a longer window.
- It also departs from step 1 of the plan note root accepted (row62-plan.md, "Shape"). The owner
  says so openly in section 2 ("no node lookup of its own"), but as a simplification, not as a
  deviation from Java.

**S2-2. The single-dep and restartable branches keep `was_done: true` for a dep that turned done
between the read and the registration, and the new doc reads as if the whole function gave
`false`.**
- The owner's own ground (plan point 1): Java's run got null for such a dep, and the dep only
  signals the node at the registration (APE:192-196), so `was_done: false` is Java's.
- A request of one dep, or one holding a restartable dep, goes to `eval_keys`
  (evaluator.rs:8029-8032) and so to `eval_dep_step`'s Done arm, which answers `was_done: true`
  (evaluator.rs:4072-4075).
- The reader is `entry_seen_in_normal_evaluation` (evaluator.rs:6088-6098): with `true` the
  function reads the value while the evaluation aborts, where Java's node is never run again
  (NodeEntryVisitor.java:234-238).
- This is behaviour of today, not introduced by the diff, and narrow. But the one-dep request is
  the common case, the doc sentence at evaluator.rs:8012-8015 states the rule without that
  limit, and section 2's "every result has `was_done: false`" is true only of the multi-dep
  branch. It is not in the owner's open rows as far as I could find.

**S2-3. A loud check is replaced by a quiet restart on this path.**
- Old: a dep that answers ALREADY_EVALUATING with no owner and no outcome fails with
  "node in flight from an earlier evaluation" (evaluator.rs:4139-4144).
- New: `eval_registered_dep` reads that state as `Rewound` and sets `restart_requested`
  (evaluator.rs:7993-8006).
- For a dep that finished and was rewound since the registration this is the Java-grounded
  reading (APE:448-449, :795-800; plan point 4), and I agree with it.
- For a node that really is in flight from an earlier evaluation, the failure is no longer
  raised on a multi-dep blocking request. Shared with the deferred path today.

### S4

- evaluator.rs:8023 "go to `Run::eval_keys` as before": history wording in a tree comment.
- evaluator.rs:8020-8021 "no dep is started before the node is registered with every dep of the
  request": true of this request's own tasks only. Another node's request can take an unstarted
  claim as soon as the dep's lock is released (evaluator.rs:7877-7888, :6422-6431), which is what
  Java allows once the child is enqueued (APE:211-213).
- deferring_lookup_test.rs:1942-1944: the last sentence describes the former engine ("an engine
  that registered `r` with `e` only then would give `p` first"), and its premise (no idle worker
  at two threads) is recorded nowhere until the held run shows red.

## The seven questions

### 1. Soundness of the new call path: sound

- `eval_requested_deps` owns `deferred` (evaluator.rs:8034-8043) across the call at :8044.
  `eval_registered_deps` owns the closure (evaluator.rs:7941), which borrows `deferred`,
  `requester` and `self`. Both frames outlive `eval_batch`.
- `eval_batch` erases the closure's lifetime (evaluator.rs:8143-8150). The pointer is
  dereferenced only in `Batch::run_slot` (evaluator.rs:2231-2242), by the thread that took the
  slot.
- `eval_batch` cannot leave before every slot is finished:
  - normal return: `guard.join()` at evaluator.rs:8211 returns only at `remaining == 0`
    (evaluator.rs:2315-2340);
  - unwind of the requester's thread: `BatchGuard::drop` takes the untaken slots and joins
    (evaluator.rs:2399-2404, :2302-2310); `guard` is declared after `batch`, so it drops first;
  - a panic in one dep's evaluation is caught in `run_slot` and rethrown at evaluator.rs:8216-8218,
    after the join;
  - a task that runs late finds its slot taken and does not touch the closure
    (evaluator.rs:8178-8183, :2371-2380);
  - a dropped task hands its slot back and the join finishes it without the closure
    (evaluator.rs:2391-2397, :2271-2277).
- An interrupt ends the waits with entries; it does not end the join early.
- `eval_requested_deps` has no early return between the registration and the call
  (evaluator.rs:8033-8044). `pre_fetch()?` is before it (environment.rs:1210-1212), `post_fetch()?`
  after the results are consumed (environment.rs:1230-1232).
- Against the existing caller: `complete_deferred` takes the vector out of `st.deferred` into a
  local and passes a `Requester` built from the environment's own fields
  (environment.rs:931-939). The new caller does the same with a local vector one frame lower and
  the `Requester` of environment.rs:1213-1217. Every condition the existing caller relies on is
  met. The `Requester` borrows are the ones the old `eval_keys` closure already shared across
  threads.

### 2. Order against Java: as Java, nothing registered twice

- `register_deferred_deps` registers the old deps first, then the new ones, each in request
  order (evaluator.rs:7828-7832), choosing `check_if_done_for_dirty_reverse_dep` or
  `add_reverse_dep_and_check_if_done` as `enqueueChild` does (evaluator.rs:7850-7858,
  APE:184-187). A done dep signals right after its own registration, inside the loop
  (evaluator.rs:7905-7925, APE:193-194). Java: APE:754-759 then :761-771;
  `Sets.intersection(newDeps, oldDeps)` keeps request order (APE:740-741).
- Evaluation starts only at evaluator.rs:8044, after the whole loop.
- Once only: the deps done at the read go to `register_done_deps` (environment.rs:1153-1166),
  the undone ones to exactly one of `register_deferred_deps` or `eval_dep`
  (evaluator.rs:8029-8033). `eval_registered_dep` registers nothing (evaluator.rs:7952-8007).
- By branch:
  - single dep, or a restartable dep in the request: `eval_keys`, unchanged;
  - done between the read and the registration: `registered_done`, signalled at the
    registration, read from the snapshot (evaluator.rs:7959-7966);
  - needs scheduling: claimed unstarted, taken by whichever thread reaches it first
    (evaluator.rs:7967-7974);
  - in error: `compute_claimed_dep` or the outcome, as `eval_dep` returns it;
  - evaluated by another thread: `wait_for` with the same arguments the old path gave
    (evaluator.rs:7983, :4147-4152);
  - rewound: `Rewound` and a restart (evaluator.rs:7984-7987, :8001-8006);
  - cycle: `eval_batch`'s cycle branch evaluates the pending deps inline, each wait detecting
    its own cycle (evaluator.rs:8137-8142, :7640-7654), the same code the deferred path uses.
- Registered and not evaluated: only a slot whose task was dropped or refused
  (`abort_slot`). The dep then stays registered, enqueued and claimed unstarted, and the request
  reads it aborted. On the old path such a dep was not registered at all. Java registered and
  enqueued it and its task never ran (AbstractQueueVisitor.java:332-339), so the new state is the
  closer one. The claim is not released at the node's end (`release_deferred_claims` reads
  `st.deferred`, evaluator.rs:5568-5575); `remove_undone_newly_requested_deps` takes the
  registration back through its unstarted-claim branch, which needs no registration record
  (evaluator.rs:6621-6637). `complete_deferred` is in the same position today.
- The done deps of the group are still registered before the undone ones
  (environment.rs:1162-1166): the owner's row 65, not this diff.

### 3. Branch conditions: the same; the refusal is unreachable

- environment.rs:1175-1178 defers unless an undone dep is restartable. evaluator.rs:8029 sends
  the request to `eval_keys` if any dep is restartable; its deps are exactly the undone ones,
  with the canonical keys (environment.rs:1203-1209).
- `register_deferred_deps`'s `check_state!` (evaluator.rs:7862-7867) fires only for a
  restartable dep, and none reaches it from evaluator.rs:8033.
- The fallback is today's path unchanged, including `eval_restartable_batch`
  (evaluator.rs:8062-8065).

### 4. Lock order and deadlock: no new hold, no lost wake

- The caller holds no node lock at environment.rs:1218: the requester's lock is scoped to
  environment.rs:1147-1152. The registration takes the dep's lock, drops it in every arm
  (evaluator.rs:7870-7895), then the requester's lock for the signal (evaluator.rs:7913-7917).
  The old path took the same two locks in the same order (evaluator.rs:4050-4063).
- Wakes: the requester's thread waits in `BatchGuard::join` on the batch's own count, not on a
  signal. A slot's wait ends when the dep's outcome is published (evaluator.rs:7667-7679).
- A commit that signals the requester while another dep is unsignalled pushes no resume
  (evaluator.rs:7472, :7492-7510); the waiting frame then returns by the wait for a slot, as the
  comment at evaluator.rs:7699-7700 says. That state existed before whenever a sibling slot had
  already registered; it is now the usual state, and it is Java's (the parent is re-enqueued only
  on the last signal, ParallelEvaluatorContext.java:124-127).

### 5. Results: observable differences besides the order

1. `was_done` is false for a dep done in the window, so its value is hidden when the evaluation
   aborts (S2-2 for the branches that keep `true`).
2. No second graph lookup at the registration, hence no second lookup or create event for a
   test listener, and S2-1.
3. The no-owner, no-outcome state reads `Rewound` with a restart instead of registering anew or
   failing (S2-3).
4. A dropped slot leaves the dep registered and claimed (question 2).
5. The requester is not "ready" until every dep of the request has signalled, so the
   inline-parent push and a parked slot's resume come at the last signal only.

- The `Rewound` check at environment.rs:1221-1227 still applies and is idempotent with the
  flag `eval_registered_dep` sets.
- Error bubbling goes to the first registered parent; with the request order kept, that is the
  requester for a dep it asked for before a sibling could ask.
- The entries returned are those of `compute_claimed_dep`, the outcome, or `wait_for`, as on
  the old path.

### 6. The dirty check: unchanged

The diff adds one function to evaluator.rs and edits nothing else there. The dirty check still
calls `eval_keys` (evaluator.rs:5951), whose body is untouched (evaluator.rs:8049-8067).

### 7. The test

- It asserts the Java-grounded order through its effect: bubbling goes to `r`, `p` runs once
  (deferring_lookup_test.rs:1992-1999).
- No timed sleep: `e` polls `blocked_in_dep_wait_for_testing` for `r` and `p`. On the new path
  `r`'s thread computes `p` inline and blocks in `p`'s wait for `e`, which makes the hook true
  for both keys (evaluator.rs:2049-2054, :532-537). `within(60)` is only a guard.
- On the new path the order does not depend on the thread count; two threads are there to make
  today's tree red. Whether it is reliably red is for the held run.
- The doc cites Java (ParallelEvaluator.java:342, APE:537-542, :761-771, :172) and no longer
  names a review item. No `// Java:` marker on the test. See S4 for its last sentence.

## What I read

- Staged: r62.diff, edit/evaluator.rs (:2189-2404, :2485-2507, :3925-4300, :4355-4404,
  :5425-5577, :6080-6213, :6405-6703, :7430-7539, :7600-8223), edit/environment.rs (:36-70,
  :840-1250), edit/deferring_lookup_test.rs (:1849-2001), run.sh (read only).
- Owner: answers/r64-landed-r62-staged.md, f1b/row62-plan.md, the row 62 line of REMAINING.md.
- Java at the pin: AbstractParallelEvaluator.java:168-216, :383-432, :722-775;
  ParallelEvaluatorContext.java:116-130.
- Not read: `compute_claimed_dep`, `managed_block_parked` and the pool internals beyond their
  docs; blaze_sky_exec's rewinding_test (left to the step's judge, as the owner planned).
