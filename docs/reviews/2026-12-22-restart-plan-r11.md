# Restart plan, erratum 11: review before stage 0b

Reviewer role: restart-plan reviewer (Fable 5.2), read-only. No Cargo, no test, no probe, no
server, no subagent, no git index command. Report written 2026-12-22, 17:28 MST (from `date`).

**Under review:** `~/.cache/blaze/work/i3/review/skyframe-restart-r11.md`, 212 lines, sha256
`22d7c80833587795058e2ef0e150c29071ae0c96cfdb3bc4006d11057b7bb3e0`. The hash was checked before
the read and again before this report was written; both equal the brief's.

**Commit read:** `43a0924c`, by `git show 43a0924c:<path>`. `git diff --stat 3634468a 43a0924c --
crates` is empty, so every code line below is also a line of `3634468a`, the commit the erratum
cites. The working tree was not read.

**Verdict: PASS**, bound to commit `43a0924c` and the erratum's sha256 `22d7c808…`. Stage 0b
(landings 0b-1 to 0b-4) may start on revision 9 as amended by errata 10 and 11. No finding is S1
or S2. Five S3 and four S4 findings are owed; each names its due point, and none is due before
0b's first landing.

Nothing was built or run. Every statement here is a reading of the erratum, the code at the
commit, and the Java at the pin.

| Rank | Count | Findings |
|---|---|---|
| S1 | 0 | |
| S2 | 0 | |
| S3 | 5 | P-1 to P-5 |
| S4 | 4 | P-6 to P-9 |

Java paths are relative to `src/main/java/com/google/devtools/build/`. "The pool" is
`crates/blaze_util/src/concurrent/fork_join_pool.rs`; "the evaluator" is
`crates/blaze_skyframe/src/evaluator.rs`.

## 1. What the r10 review's section 8 owes

| Owed | Entry | State |
|---|---|---|
| N-34 (P2): two passes only for an inline commit; Java's loop elsewhere; PORT note; deleted in stage 7 | F1 | There, and the text is right, with P-1 (the reason given for "no new run order") and P-7 (the enqueue condition) |
| N-35 (P2): E9's counts over several oracle runs, names, a tool under `scripts/` | F7 declines it | Not answered here: P-5. Due before stage 2's gate, so it does not hold 0b |
| E1 P3: depth across fresh threads, "fresh threads started", the record's level, which record | F2 | There and right; the code matches (section 3). Wording: P-8 |
| E2 P3: the owner is of one lending; r9's third N-30 test is the pool's case | F3 | There and right |
| E3 P3: the variant's graph spelled out | F4 | There and right. I walked Java's one-thread order by hand: commits `u2, u1, c, B, Z, A, P`, so the tail is `B, Z, A` |
| N-33 P3: `:337` is `ensure_worker_for_queued_tasks`; where its failure goes | F5 | There and right, and a sixth place is added. Wording: P-6 |
| E1 P4: workerd's reading is reported | F6 | There and right (decisions, entry of 2026-12-13 15:07, and root's word at decisions `:5092`) |
| Engine re-check 4, R-3 | F8 | The three names are added to the list and the pattern. Gaps: P-2, P-3, P-4 |

F4's walk, for the record. `P` forks `u1, u2, A, Z`; the worker pops `Z` (waits on `u2`), `A`
(forks `B`, registers first), `B` (forks `c`), `c` (waits on `u1`), `u2` (commits, pushes `Z`),
`Z` (registers with `B` after `A`), `u1` (pushes `c`), `c` (pushes `B`), `B` (pushes `A`, then
`Z`), `Z`, `A`, `P`. Java: ParallelEvaluatorContext.java:123-128.

## 2. Code cites at `3634468a`

All checked with `git show`. "Right" means the line holds what the erratum says.

| Entry | Cite | State |
|---|---|---|
| F1 | evaluator `:5496` `signal_parents_and_enqueue_if_ready` | Right |
| F1 | `:5502-5519` (the loop only signals) | Right |
| F1 | callers `:4351`, `:5060`, `:5096`, `:5252` | Right; a bare-name grep finds these four and no other |
| F1 | `:3533` `publish_outcome_of_claim` | Right (it is the call in `compute_claimed`, after the commit returned) |
| F1 | `:5491-5494` the loop's doc | Right |
| F2 | `:67` `DEPTH_BELOW` | Right |
| F2 | `:3305-3311` (handed to the fresh thread) | Right |
| F2 | `:156`, `:1125`, `:3328` `fresh_threads_started` | Right |
| F2 | `:1152` `server_logger::info` | Right; `Level::Info` (blaze_util `server_logger.rs:52-60`) |
| F2 | `:1156-1157` (` pools=[...]`) | Right |
| F2 | `:1110` `peak_threads`, "so far" | Right (the words are on `:1109`) |
| F2 | `tests.rs:2057` | The doc line; the test is `:2060-2073`. P-9 |
| F3 | pool `:734`, `:735-743` | Right |
| F5 | pool `:533-538`, `:543` | Right |
| F5 | pool `:843` (outside `run_worker`'s catch, `:635-638`) | Right |
| F5 | pool `:577-614`, `:601`, `:602-613` | Right |
| F5 | pool `:347` in `:338-349`, `:492`, `:689`, `:913` | Right |
| F5 | evaluator `:2862-2875`, `:2871` | Right |
| F5 | evaluator `:343-351`, `:2744`, `:2500`, `:3337-3347` | Right |
| F8 | evaluator `:192-215` `RunBudget`, `:195` | Right |
| F8 | evaluator `:505-507` `max_threads` | Right |
| F8 | blaze_sky_top `skyframe_build_view.rs:1400` | Right |
| F8 | blaze_exec `evaluation_stack.rs:8` (the file is `src/exec/evaluation_stack.rs`) | Right |
| F8 | pool `:207`, `:289`, `:360`, `:583`, `:396` | Right |
| F8 | `executor_wiring_test.rs:800`, `:861-862`, `:958`; tests `:802`, `:863`, `:960` | Off by one in places. P-9 |

No cite is wrong in a way that changes a statement. The file of the three tests is
`crates/blaze_skyframe/src/tests/executor_wiring_test.rs`.

Plan cites: r9 `:1090` (the third N-30 test), `:1085-1087` (N-29's graph), `:1474-1524`
(section 11) are right.

## 3. Java cites

| Cite | State |
|---|---|
| `skyframe/ParallelEvaluatorContext.java:125-127` | Right: `signalDep`, then `enqueueEvaluation` if `evaluationRequired || parent.supportsPartialReevaluation()`, parent by parent. See P-7 for the second half of the condition |
| `skyframe/NodeEntryVisitor.java:239-240` | `enqueueing` is `:240`; `:239` is a closing brace. P-9 |

F5 names no Java line for where a failed start goes. The Java that applies to two of its six
places is `lib/concurrent/AbstractQueueVisitor.java:321-341`: P-6.

F2 against the code (check 5). The counter step is as described:
- The peak is `DEPTH_BELOW + DEPTH`, taken at each inline computation (evaluator `:3573-3581`).
- A fresh thread starts when `DEPTH >= max_inline_depth` (`:3365`).
- The test (`tests.rs:2060-2073`) evaluates `Chain(40, 0)`, which is 41 keys, with parallelism 1
  and `max_inline_depth` 4. It asserts a peak of 41 and 10 fresh threads. By the rule at `:3365`
  the fresh threads are the keys at depths 5, 9, …, 41, which is ten. So the two expected values
  follow from the code, not only from a run.
- The record is written once per `evaluate` (`:1210`).
- `ffc12710` is checkpoint 57l, and its evaluator holds the counters.

## 4. Findings

### P-1 (S3). F1: the reason for "no run order Java cannot give" does not cover parents of another pool

- **Erratum:** F1, PORT note: "Neither gives a run order Java cannot give, since the two parents
  go to different deques."
- **Code:** the pool `:886-914`. A task from a worker of the pool goes on that worker's deque
  (`:896-897`). A task from any other thread goes on the pool's one submission queue (`:910`),
  which a worker takes oldest first (`:776`).
- **Java:** ParallelEvaluatorContext.java:125-127; NodeEntryVisitor.java:243-258 (the pool is
  chosen by the key).
- **The interleaving it misses.** `P1` and `P2` are keys of pool `X` (CPU-heavy, or the
  execution pool). The inline commit runs on thread `T1`, and the other signaller is `T2`;
  neither is a worker of `X`. Then both enqueues are submissions to `X`, into one queue.
  - In Java `T1` calls `execute(P1)` before it signals `P2`, so `P1` is always submitted first.
  - With two passes (difference 2), `T2` can submit `P2` before `T1` submits `P1`.
  - If `X` has one thread (a CPU-heavy pool of one, or `--jobs=1`, beside a regular pool of
    several), the Rust pool then runs `P2` before `P1`.
- **Is that an order Java cannot give?** Probably not: the JDK's pool does not promise an order
  between submissions of two different threads. But that is a property of the JDK, whose source
  is not in the pin's tree (r9 `:168-175` says so, and takes pool orders from probes). I did not
  read the JDK. So for this case the erratum's claim is likely true and its reason is wrong.
- **Same-pool case:** sound. `T1` and `T2` push on their own deques (or their takers'), one
  running thread per deque. Java can give both orders there by timing.
- **Other interleavings I tried, and found covered:**
  - An abort between the passes: Java gives the same events when the abort comes earlier.
  - A later parent made ready by another thread while the inline parent's place is decided:
    this commit pushed nothing later, so the stack returns into the parent, as Java pops it next.
  - A partial-reevaluation parent: Java's signal and mailbox write are not atomic either.
  - One thread: nothing runs between the passes.
- **Change:** the PORT note gives the reason per case. Own-deque pushes: different deques.
  Submissions to another pool: the JDK evidence, with the source lines cited by line only, or a
  two-submitter probe against the oracle. The step's test at more than one thread asserts no
  order between `P1` and `P2` in the submission case.
- **Due:** with the return's step, as F1 itself.
- **Why S3 and not S2:** the plan fixes orders only at one thread, where this cannot arise; the
  code is not written; the claim is in a note that the step's review reads.

### P-2 (S3). F8: the measurements of the blocking model are not in the list or the pattern

F8 adds `refused_starts`, which is one of erratum 10's E1 measurements. The others measure
things that also end in stage 7, and neither section 11's list nor the pattern names them:

| Item | Lines | After stage 7 |
|---|---|---|
| `DEPTH_BELOW` | evaluator `:63-67`, `:3305`, `:3311`, `:3581` | Nothing sets it |
| `inline_depth_peak`, `peak_inline_depth()` | `:149-152`, `:1114-1120`, `:3578-3581` | Reads 0 for ever; a public getter, so no compiler warning |
| `fresh_threads_started`, its getter | `:153-156`, `:1122-1127`, `:3326-3329` | Reads 0; its docs hit the pattern through `compute_on_fresh_thread` and `max_inline_depth`, the names do not |
| The record's fields | `:1136`, `:1148`, `:1156-1160` | Two fields are constant, one is gone |
| The pool's `peak_blocked` | pool `:206`, `:288`, `:358`, `:394`, `:535` | Counts `managed_block`, which the engine no longer uses |
| `EvaluatorThreads::reserve` | evaluator `:160-179` | Only `RunBudget` calls it (`:207`); the compiler flags it |

Readers of `refused_starts` that F8 does not name:
- evaluator `:1136` and `:1148`, the record's fourth pool field (the pattern does catch these);
- `fork_join_pool_test.rs:601`;
- `scripts/skyframe/par-probe:47-48`, which parses the record and is outside `crates/`, where
  the check does not look.

`MERGED_EVALUATION_MAX_THREADS` (blaze_sky_top `skyframe_build_view.rs:1333`, `:1391`) is
upper-case and is not matched by `max_threads`. The constant becomes unused, which the compiler
flags; the comment at `:1391` does not.

- **Change:** section 11's "Blocking requests" item also gets the E1 measurements of the inline
  computation and of blocking (`DEPTH_BELOW`, `inline_depth_peak` and `peak_inline_depth`,
  `fresh_threads_started`, `peak_blocked`, the record's fields for them). The pattern gets
  `DEPTH_BELOW|inline_depth|fresh_threads_started|peak_blocked|MAX_THREADS|`. Section 9's
  paragraph from E1 says that the inline-depth reading ends with stage 7. `par-probe` is named
  as a reader that stage 7 edits.
- **Due:** next erratum; at the latest before stage 7's check is run.

### P-3 (S3). The blocking form of `depend_on_future` is a new wait the plan does not name

- **Erratum:** "Where each entry stands": today's landings added `depend_on_future`, and "None
  of these is a thread start, a signal loop or a lending." That is true. But it is a new wait of
  a blocking frame, landed after revision 9 and erratum 10 were written.
- **Code:** `crates/blaze_skyframe/src/environment.rs:519-557`. In normal evaluation the calling
  thread waits in `managed_block(false, …)` (`:539-551`): not forced, no `park` in the activity
  account, no deque record. The note (`:501`) says "restart plan stage 0b brings Java's".
- **Plan:** r9 `:1394-1395` still lists `depend_on_future` as `unported!` until stage 0. Section
  6 has no state for a blocking function that waits for a future. Section 11 does not list this
  wait. The pattern does not hold "blocking form" (the words of `:501` and of PORTING.md), nor
  `managed_block`.
- **Reach today:** a grep of `depend_on_future` over `crates/` at the commit finds no caller of
  the environment's method outside tests. The product's users are the action functions, which
  become restartable in stage 5a (r9 `:465`, `:551`, `:569`) and then use Java's form. So no
  product behaviour is at stake, which is why this is S3.
- **Java:** AbstractSkyFunctionEnvironment.java:105-115; NodeEntryVisitor.java:152-171 (the
  node is enqueued again from the thread that completes the futures).
- **Change:** one entry that says:
  1. 0b brings Java's form for a restartable function only (r9 `:388`);
  2. a blocking function keeps today's wait until stage 7, with its return by `end_block` and no
     resume task, and no product function reaches it;
  3. section 11's list gets "the blocking form of `depend_on_future` (environment.rs wait loop,
     its note, evaluator.rs `:473`, `:3757`, lib.rs `:144-145`)" and the pattern gets
     `blocking form|`;
  4. r9 `:1394-1395` no longer holds for `depend_on_future` and `get_state`.
- **Due:** next erratum; item 1 before the 0b landing that touches `depend_on_future`.

### P-4 (S3). F8: "Stage 7 runs them" does not say how, and R-3 asked

- **Erratum:** F8, "The tests that wait for it."
- **Code:** both stage-7 tests set `max_threads: 1` (`executor_wiring_test.rs:841`, `:911`), the
  field F8 deletes in the same stage. They cannot run unchanged. Re-check 4's R-3 said: "they
  are rewritten without it or leave with it; the reason could say which."
- The third test (stage 5) sets `max_threads: ROOTS + 1` (`:1036`), so its un-ignore in stage 5
  keeps a line that stage 7 must remove.
- Other tests of the cap, which F8 does not mention: `executor_wiring_test.rs:108`, `:199`,
  `:243`; `tests.rs:1997`; `stall_gate_test.rs:830`.
- **Change:** F8 says for each of the two tests whether stage 7 removes the `max_threads` line
  and un-ignores it (it then asserts that a batch's keys run on the pool's `parallelism`
  threads, which is Java's property) or deletes it with the cap. I recommend the first. It names
  the other five sites as edited in stage 7. All of them are Blaze-only tests with no JUnit
  counterpart, so no Java test is lost either way.
- **Due:** next erratum.

### P-5 (S3). F7: N-35 is declined without a record I can find

- **Erratum:** F7: "Not mine: root gave it to the server thread".
- **Record:** decisions `:5088-5091` lists N-35 as owed after erratum 10. A later entry
  (`:5138-5141`) lists the profile event counts (N-35) as "listed, not blocking", with "no
  thread or reviewer pass of their own for now". I found no line that gives it to the server
  thread. I did not read the whole of `docs/decisions.md`.
- **Effect:** E9's acceptance sentence (erratum 10 `:230-234`) stays as it is: "exact" counts
  from one oracle run, no repository or package named, no tool. A stage 2 gate would be judged
  on it.
- **Change:** F7 cites the decisions entry by date and time, and says that E9's sentence is not
  final until N-35's counts are in an erratum.
- **Due:** as the r10 review set it: the package line before stage 2's gate, the rest before
  stage 4's. It does not hold 0b.

### P-6 (S4). F5: the `execute` entry is inexact, and Java's path for it is already ported

- **Erratum:** F5, "`execute` … raises no count before the start, so there is nothing to
  restore. N-33's step gives its failure the same handling as the other places".
- **Code:**
  - `execute` queues the task and raises `queued` (pool `:910-911`) before `signal_work`
    (`:913`); `push_own` does the same (`:490-492`). The task stays queued after a failed start.
    That is right, and nothing is to be restored, but "raises no count" is not what the lines do.
  - The evaluator submits through the visitor (evaluator `:2716-2719`). The visitor catches what
    `execute` throws and records it (blaze_util `abstract_queue_visitor.rs:406-426`, then
    `record_error` `:483-495`).
- **Java:** lib/concurrent/AbstractQueueVisitor.java:321-341 (`recordError` when the runnable
  did not run), `:382-395`.
- **Effect:** none if the step reads the code. If it adds a second handler (`note_crash`) on top
  of the visitor's, one failure is reported twice.
- **Change:** F5 says that a failed start out of `execute` or `push_own` unwinds into the
  visitor's catch, cites both the Java and the Rust lines, and has the step's test assert that
  path.
- Two smaller points in the same entry:
  - `thread_exited` (evaluator `:2778-2794`) also ends in `apply`, from `CountedTask::drop`
    (`:348`) and `ThreadExit::drop` (`:326-329`). The remedy (the catch in `apply`) covers it;
    the example names only `task_dropped`.
  - `apply`'s first arm (`:2863-2864`, `submit_root_task`) is the sixth place again.
- **Seventh place (check 6):** none. `add_worker` is called at `:347` and `:525` only.
  `signal_work_locked` is called at `:514`, `:543`, `:689`, `:843`; `signal_work` at `:492` and
  `:913`. `push_own` is reached from `fork` (`:444`) and from `execute` on a worker of the pool
  (`:897`), both through `:492`. So the six leaf lines of F5's table are complete. The pool's
  diff from `2c8eca08` to `3634468a` adds only measurements, so `execute`'s start was there when
  E4 counted four.

### P-7 (S4). F1: "enqueue it if it became ready" is half of Java's condition

- **Erratum:** F1, "Every other commit"; E4's first pass "records which became ready".
- **Java:** ParallelEvaluatorContext.java:126: `evaluationRequired ||
  parent.supportsPartialReevaluation()`. A parent that supports partial reevaluation is enqueued
  at every signal (NodeEntryVisitor.java:207-225).
- **Plan:** partial reevaluation comes in stage 0 (r9 `:388`, 5.4).
- **Change:** both loops enqueue by `:126`'s condition; the first pass records such a parent
  too.
- **Due:** with the return's step.

### P-8 (S4). F2: wording

- "A gate reads the last record of the clean build, which is also its highest." True while one
  evaluator writes every record of the build. The counters are new with each evaluator
  (evaluator `:872`, `:959`). Safer, and what the r10 review asked for: "the highest of the
  clean build's records".
- The ` pools=[...]` part is "since the pool was made" (`:1135-1137`), another lifetime than the
  three values. F2 could say so.
- E1's replacement paragraph for section 9 says "the number of frames past `max_inline_depth`"
  (erratum 10 `:48`), which is neither of the two phrases F2 replaces. r9 `:946` and `:1151`
  ("frames past 32") have the same old wording.
- E1's "if the peak depth stays under 32" is now read from the new peak. No fresh thread means
  `fresh_threads_started` is 0 (a peak of exactly 32 starts none, `:3365`). The sentence should
  rest on that counter.

### P-9 (S4). Cites that are off by a line

- `tests.rs:2057` is in the test's doc; the test is `:2060-2073`.
- `executor_wiring_test.rs:802`, `:863`, `:960` are the `#[ignore]` lines; the functions are
  `:803`, `:864`, `:961`. The PORT notes are `:799-800`, `:861` and `:957-958`.
- NodeEntryVisitor.java: `enqueueing` is `:240`.

## 5. Check 8: today's landings up to `3634468a`

- Step 9 (`depend_on_future` in error bubbling records the future and returns): touches none of
  F1 to F6. Bubbling runs on the evaluating thread after the pools have stopped (r9, "Other ends
  of the wait"), so no pool order is at stake. What the erratum should have taken up is the
  normal-evaluation half: P-3.
- `get_state`, the keep_going predicate, the mailbox class, `delete_matching_for_testing`: none
  is a wait, a thread start, a signal loop or a lending. I agree with the erratum there.
- The pool changed by measurements only since `2c8eca08`.

## 6. Check 9: contradictions with revision 9 or erratum 10

The header says the erratum wins where it differs, and each entry that changes earlier text says
which text: F1 (E4's N-29 entry), F2 (E1's two phrases), F3 (E2's "tied to the task's
`ResumeTicket`"), F4 (E3's graph sentence), F5 (E4's "four places" and "the pool's
constructor"), F8 (section 11). I found no silent contradiction. Two earlier texts are left
stale without a word: r9 `:1394-1395` (P-3) and E1's third phrase (P-8).

## 7. What I did not read

- The JDK. P-1's last step rests on that.
- Revision 9 outside `:140-202`, `:246-254`, `:384-390`, `:462-472`, `:717-741`, `:800-830`,
  `:880-975`, `:1075-1100`, `:1140-1190`, `:1390-1400`, `:1460-1530`.
- The first draft of 2026-12-13 beyond its head.
- `docs/decisions.md` beyond `:5002-5013`, `:5086-5094`, `:5108-5111`, `:5138-5141` and a grep
  for N-35.
- `docs/reviews/2026-12-22-engine-steps.md` beyond its outline; I took A-1 from the re-check.
- The evaluator outside the ranges cited here; in particular the batch code, the wait graph and
  the stall gate.
- `named_fork_join_pool.rs`, `multi_executor_queue_visitor.rs` and `node_entry_visitor.rs`. That
  the evaluator's submissions reach `execute_with_executor_service` (P-6) is read from
  `abstract_queue_visitor.rs:395-427` and the Java, not from each forwarder.
- Whether a command can make more than one evaluator, beyond a grep of
  `EvaluatorBuilder::new()` (P-8).
- `scripts/restart-inventory check` was not run (I run nothing).

## 8. Owed

| Finding | Rank | Due |
|---|---|---|
| P-1: F1's reason per case; evidence for the submission case | S3 | With the return's step |
| P-2: the E1 measurements in section 11's list and pattern | S3 | Next erratum; before stage 7's check |
| P-3: the blocking form of `depend_on_future` in the plan | S3 | Next erratum; item 1 before 0b touches it |
| P-4: what stage 7 does with the cap's tests | S3 | Next erratum |
| P-5: N-35's owner on record; E9 not final | S3 | Before stage 2's gate |
| P-6: F5's `execute` entry, with Java's catch | S4 | With N-33's step |
| P-7: Java's enqueue condition in both loops | S4 | With the return's step |
| P-8: F2's wording | S4 | Next erratum |
| P-9: cites | S4 | Next erratum |

## 9. For root

- The plan that 0b starts on is three files under `~/.cache/blaze/work/i3/review/` (r9, r10,
  r11). `docs/skyframe-restart.md` at the commit is revision 4 (1,132 lines), and PORTING.md
  `:173` points readers to it. The three test docs cite "restart plan erratum 11", which is in
  no file under `docs/`. This is the second half of R-3, and the erratum cannot close it by
  itself.
- `docs/STATUS.md:133-134` still says that the parallelism regression waits for stage 0b. The
  ruling of 15:36 and the tests' reasons say stage 5 and stage 7.

**Verdict: PASS**, bound to commit `43a0924c` and to the erratum's sha256
`22d7c80833587795058e2ef0e150c29071ae0c96cfdb3bc4006d11057b7bb3e0`.
