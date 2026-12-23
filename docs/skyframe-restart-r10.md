# Restart plan, revision 10: erratum to revision 9

Author: I3. Date 2026-12-13. This is an erratum, not a rewrite. Revision 9 stays as it is
(`skyframe-restart-r9.md`, sha256 `a2f248da771c48d2b764983cf1e4325a209508d9fac7261b4d0cb01c84e049fd`,
PASS in `docs/reviews/2026-12-13-restart-plan-r9.md`, commit `2b484860`). Each entry below names
the revision 9 lines it changes or adds to, and its due point. Where an entry and revision 9
differ, the entry wins. Code lines are of `2c8eca08` (checkpoint 57k), read by `git show`. Java
paths are relative to `src/main/java/com/google/devtools/build/`.

Root's order after the suites: the invalidation step, the two crash tests, the depth and
thread-peak counter (E1), N3, then 0b by the plan. The return's step (state 1's step 4 with
N-29 and N-31) does not land before E2 and E3 are in its tests.

## E1. O-1: thread peak and inline depth from 0b's gate, read from a product build

Changes :1146-1161 (N-33, "measured, not bounded") and section 9's paragraph at :1342-1345.

- **The counter step comes before 0b's gate.** It does not wait for stage 2. It lands after this
  window's suites, ahead of N3 (root's order). What it adds to the evaluator:
  - the peak inline depth (the highest `DEPTH` reached, evaluator.rs:3177-3179);
  - the number of frames computed past `max_inline_depth` (each call of `compute_on_fresh_thread`,
    :2927);
  - next to `peak_threads` (:980).
  All three are marked `PORT: no Java counterpart (measurement)`.
- **The product reader.** `peak_threads` has no reader outside tests (tests.rs:2002, :2009, :2052).
  The step writes one record at each evaluation's end through `blaze_util::server_logger::log`,
  which the runtime routes to the server log (server_logger.rs:1-6): peak threads, peak inline
  depth, frames past the limit. A gate reads the record of the clean build of each corpus project
  from that project's server log. The record is a log line, not an output the oracle judges.
- **The base.** It is measured on the tree before 0b's mixed-mode code (0a's tree with the counter
  step), for a clean build of brotli and re2 and for the workerd timing of section 9. It is
  written into section 9's results before 0b's gate is run.
- **The limit (root's ruling, 2026-12-13, recorded by root in `docs/decisions.md`).** If the peak
  is above 512 threads on any corpus project at any gate, from 0b's gate on, it goes to root
  before that gate is called passed. A rise against the previous gate is reported with its cause,
  as before.
- **0b in particular.** N-31 (E3) forces today's waits for a key another thread owns, and N-29's
  park reaches the all-blocking product. Both land in 0b. So 0b's gate is the first where the
  peak can rise past 512, and its reading is compared with the base above.
- **The inline depth (review section 5).** If the corpus peak depth stays under 32, a corpus gate
  never builds a frame on a held slot end to end. Stage 2's results (and 0b's) must then say that
  the matrix's N-28 tests are the only evidence for it.

Replacement for the section 9 paragraph at :1342-1345:

> From stage 0b's gate on (revision 10, E1, O-1), the stage's results record, for a clean build
> of each corpus project: the peak thread count of the server (`peak_threads`) and the inline
> depth (peak, and the number of frames past `max_inline_depth`), read from the server log's
> measurement record. The base is the reading on the tree before 0b's mixed-mode code. A rise
> against the previous gate is reported with its cause. A peak above 512 threads on any corpus
> project comes to root before the gate is called passed (root's ruling, `docs/decisions.md`).
> If the peak depth stays under 32, the results say that no corpus build reached a frame on a
> held slot.

## E2. O-2: the lent slot goes back at the task's end, not when a frame unwinds

Replaces the last sentence of the N-30 paragraph at :896-899 ("A frame that unwinds (a panic) on a
lent slot gives the slot back ... on a worker's own slot"). Due: before the return's step lands.

> A lent slot goes back to its taker once, either at the end of the task it was lent to or at a
> park of that task's stack, whichever comes first. The task's end covers every way a task ends:
> a normal return; an `Aborted` return after the engine caught a function's panic in an inline
> frame (evaluator.rs:3178-3201), where the stack runs on to the task's end and the slot is not
> given back at the frame; and a panic that leaves the task's runnable (`work_loop` :694-703,
> `run_worker` :599-607), where the slot goes back before the task's end lowers `running`. A
> single owner, tied to the task's `ResumeTicket` and not to a frame, makes the one give-back:
> its drop at the task's end gives the slot back unless a park already did. So the stack and the
> taker never both run on the slot, and the slot is never given back twice.

New tests in the matrix (:1088-1091, N-30), written before the code:
- At one thread, a function panics in a resumed inline frame (the frame resumed on a lent slot,
  the panic in a dep it computes inline). Expected: no second runner while the stack runs on to
  its task's end, the slot back once (the pool's counts equal to before the park), and the crash
  reported as today.
- The same with the panicking frame on a fresh thread past `max_inline_depth` (N-28).

## E3. O-3: N-29's rule covers a waiter's resume, and it reaches today's product

Changes :949-962 (N-29) and :963-972 (N-31). Due: before the return's step lands.

- In the rule's text at :953-955, "has pushed a task at a place after its inline parent's (a
  restartable parent registered after the inline parent)" becomes: "has pushed a task or a resume
  at a place after its inline parent's (a restartable parent, or the resume of a waiter, N-31,
  registered after the inline parent)".
- The sentence at :960-961 ("Only a restartable parent is pushed by a commit, so this arises only
  in the mixed mode.") is deleted. In its place:

> From the step that lands the return, a commit also pushes the resume of a blocking waiter
> (N-31). So the rule applies in the all-blocking product of 0b too: every wait for a key that
> is computed inline under a parent parks the owner's stack at the commit when a waiter
> registered after that parent. That costs a park, a thread start or wake, and two lendings,
> where today one notify is enough. Section 9's timings apply to 0b (:1334-1335), and this is
> where a rise in them comes from.

- N-31's test (:1092-1093) gets a variant: blocking `A` computes `B` inline, `B` waits for
  restartable `c`, and blocking `Z` asks for `B`. At one thread the expected order is Java's
  `B, Z, A`. Java pushes `A` and then `Z` at `B`'s commit (ParallelEvaluatorContext.java:120-127)
  and pops `Z` first. If the rule left the waiter out it would give `B, A, Z`, which is wrong.

## E4. The P3 lines of the review

Each is due before the step it concerns lands.

**N-28 (:919-948):**
- *Nested fresh threads.* `hold` passes on the identity the holding thread has, so a fresh thread
  started by a fresh thread (at depth 2 x 32) stands for the same worker: same pool, same deque,
  same slot. The N-28 test's chain is long enough for two fresh threads (with
  `max_inline_depth` 2, a chain of five blocking nodes over the restartable child).
- *A push after the join.* The N-28 test asserts that an inline parent pushes one task after the
  fresh thread's join has returned. That task lands on the taker's deque (the slot is still lent
  to the task) and runs before the second root `s2`.
- *Who parks at the boundary.* When N-29's rule applies across the boundary, the child runs on the
  fresh thread and its inline parent on the worker under it, joined. The fresh thread parks: it
  is the thread that runs and holds the slot (or the lent slot), and the park gives that slot
  back. The joined worker does not park: it stays in `h.join()`, holds no slot, and takes no task,
  as at :938-940. When the resume is taken, the fresh thread goes on, returns, and ends, and the
  joined worker continues the parent on the same slot. The slot belongs to the task (E2), so it
  does not change hands between the two threads.

**N-29 (:949-962):**
- *How the commit knows that a later place will push.* By looking ahead. The signal loop
  (`signal_parents_and_enqueue_if_ready`, evaluator.rs:5062; Java
  ParallelEvaluatorContext.java:120-127) runs in two passes over the reverse deps, in their order:
  1. The first pass signals each one and records which became ready, and of what kind: a
     restartable task, a waiter's resume, or the inline parent.
  2. The second pass pushes, in the same order. It pushes the inline parent's resume at that
     parent's place only if a later place pushes.
  The deque order is the one Java's single loop gives. Nothing can pop between the passes at one
  thread. At more threads, the committing task is running throughout, and each enqueue is counted
  with its push (state 4's counting order), so no false quiescence can be seen. Only the last
  signaller pushes a node, so nobody else enqueues a parent that is ready but not yet pushed.
  There is no provisional resume to withdraw.
- *A batch parent that is not ready.* If the inline parent's signal does not make it ready (a
  batch with other children still undone), Java pushes nothing for it, and Blaze pushes no resume
  either: the stack returns into the parent at once. The parent's own wait for its remaining
  children is not met, so it parks next by state 1's rule. It pushes nothing then, because its
  children were enqueued when it requested them. No task runs on that thread between the commit
  and that park. So the tasks pushed after its place are on the deque in Java's order, the
  continuer takes them newest first, and the parent's resume comes at the last child's commit.
  This also covers a task pushed before such a parent's place: that task is on the deque under
  the later ones, in Java's order. The reviewer saw the case only through state 3 and a
  taken-over unstarted claim. In both, the not-ready parent is a parked frame, so it is the same
  case.

**N-32, step 2 (:818):** "and after it until the deque is empty" applies only to a return on a lent
slot. After a return by `end_block`, the record is removed when the block ends (revision 8's
rule), and the worker goes on with its own deque. Replacement:

> ... records the worker's deque as parked (a stack per pool, the latest park on top). After a
> return on a lent slot, the record stays until the deque is empty (revision 9, N-32). After a
> return by `end_block`, it is removed when the block ends (revision 8), so a continuer never
> takes from a live worker's deque at more than one thread.

**N-31 (:970-971), its other ends.** Two ends are added to "an 'in cycle' answer, the stuck rule,
an abort", and both return by `end_block`:
- a `DoneKind::Rewound` entry (evaluator.rs:5151-5153: the node was rewound after its commit and
  nothing evaluates it now);
- a dropped hand-off (`HandedOff::Dropped`). The requester returns by `end_block` and then
  computes the key itself, as today.

**N-33 (:1156-1158), a thread that cannot start.** Today's code already restores the worker list,
`live`, and the reservation before the panic (fork_join_pool.rs:561-567). Two things remain:
- `begin_block` raises the caller's counts (:494-500) before it may start a thread (:505), and
  `managed_block`'s guard is not armed yet (:427-447). The step restores those counts before
  the failure leaves `begin_block`.
- `worker_exit` starts a thread (:803) outside `run_worker`'s catch (:595-598), so a failure
  there does not reach the crash handler (:609-614). The step catches it and hands it to the same
  handler.

The four places that can start a thread through `signal_work_locked` are :455, :505, :649 and
:803. The pool's constructor calls `add_worker` directly (:337) and has no counts of its own to
restore. In both cases the crash follows the path `compute_on_fresh_thread` already takes
(evaluator.rs:2968-2978, `note_crash`), as Java's `Thread.start` failure is an
`OutOfMemoryError`. The step cites the Java crash path it follows.

The test's "ends as section 9 states" (:1097) becomes: "the pool's counts are as before the
start; the evaluation ends with the crash, its text naming the failed thread start". A line is
added to section 9: "A failed thread start is a crash, not a measurement: the gate fails."

**State 4's account (:1172-1184).** It now says what the two new waits count as:
- A queued resume task is a queued task of its pool.
- A stack running on a lent slot is a running thread.
- The taker that lent its slot counts as neither: its slot is counted once, with the stack.
- A frame parked by N-29 or N-31 is a parked thread whose condition is its resume.

So while a resume is queued the queues are not empty, and while the stack runs a thread is
running. Neither wait can be taken for quiescence.

## E5. N2's gate sentence for stage 5a (engine re-check 2 at `af022309`)

Added to stage 5a's gate in section 9 (root's words):

> `scripts/skyframe/action-order-probe` on the commit's binary, both sides, ten runs, both cases
> `EQUAL`, with the one-pool fork-order probe still equal.

N2's order part stays open until that gate (revision 7, N-22).

## E6. P4

The sentences cited at `fork_join_pool.rs:381-385` (r9 :924, :930) are at `:380-383`.

## E7. The estimate

I take the reviewer's figure: 4-7 days for revision 9's items, instead of 2-4. E1 to E4 add tests
but fit in it. Changes to :352, :621, :633 and :638:

| | Revision 9 | Revision 10 |
| --- | --- | --- |
| Stage 0b, I3 | 23-35 | 25-38 |
| Owners, in all | 97-142 | 99-145 |

## E9. Profile scopes opened inside a SkyFunction (root's ruling, S2)

Root's ruling comes from the server thread's reading of the profile event counts: the oracle
against Blaze on the probe workspace of `~/.cache/blaze/work/debugger-fix/probe-pa/`, files
`lanes-oracle.profile.gz` and `lanes-blaze-after.profile.gz`, with totals 560/536, 9/3 and 7/5.
Every difference is a profile scope opened inside a SkyFunction. Java records one event per
restart; the blocking engine records one per evaluation. The sites, with oracle/Blaze counts:
- `BazelModuleResolutionFunction.java:157` "discovery": 13/1.
- `ModuleFileFunction.java:194-196` "fetch module file": `bazel_tools@_` 3/1; registry modules
  2/1 for those that ask for the shared `RegistryKey` before it is done, which is timing.
- `RepositoryFetchFunction.java:156-157`: 4/1, 3/1, 2/1.
- `PackageFunction.java:1084-1085`: 2/1, 2/1.

The finding closes with the stages that make these functions restartable: stage 2 (PACKAGE) and
stage 4 (module files, resolution, repository fetch). Added to section 9's "Events, progress
receiver and profile" (:1379-1383), as the acceptance of stages 2 and 4, each for its own
functions:

> The counts of these profile event names on the probe's workspace
> (`~/.cache/blaze/work/debugger-fix/probe-pa/`), against the oracle's profile. Exact for the
> fixed ones: "discovery" 13; "fetch module file" for `bazel_tools@_` 3; "Fetching repository"
> 4, 3 and 2; package creation 2 and 2 (stage 2). "fetch module file" for each registry module:
> within the timing range, 1 or 2.

## E8. Where the review's findings are answered

| Finding | Entry |
| --- | --- |
| O-1 | E1 |
| O-2 | E2 |
| O-3 | E3 |
| P3, N-28 (three lines) | E4 |
| P3, N-29 (look-ahead; a batch parent that is not ready) | E4 |
| P3, N-32 step 2 | E4 |
| P3, N-31's other ends | E4 |
| P3, N-33 | E4 |
| P3, state 4 | E4 |
| P3, the estimate | E7 |
| P4 | E6 |
| Engine re-check 2, N2 (gate sentence) | E5 |
| Root: profile scopes per restart (S2) | E9 |
