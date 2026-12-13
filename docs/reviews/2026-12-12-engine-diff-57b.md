# Review: the engine from checkpoint 56 to checkpoint 57b (repairs of the deferring lookup)

- Role: read-only reviewer. Model: Fable 5.2.
- Commit read: `084c8c44` (checkpoint 57b). Base: `2e043e0` (checkpoint 56).
  Subject: `git diff 2e043e0 084c8c44 -- crates/blaze_skyframe` (31 files, 4348 lines added,
  623 removed).
- I read the commit, not the tree: `git show`, `git diff`, and a `git archive` export of
  `084c8c44` at `~/.cache/blaze/work/review-engine-diff-57b/src`. Line numbers below are at
  `084c8c44`. Java lines are at the pin (`~/.cache/blaze/src/bazel-9.3.2/src/main/java`).
- I ran no Cargo, no rustc, no tests, and edited nothing but this file.
- Clock (`date`): started Sat Dec 12 21:35:44 MST 2026, probes 21:53:07 to 22:03:29, report
  finished 22:08:55.
- Verdict: **STOP**, bound to `084c8c44`. One blocking finding, NEW-1 (section 3). It is at the
  end of this file again.

## What I read

Documents, in full: `AGENTS.md`; `PORTING.md` (Fidelity, Skyframe); the restart-model section
of `docs/STATUS.md`; `docs/reviews/2026-12-04-deferring-lookup.md`;
`docs/reviews/2026-12-04-deferring-lookup-response.md`;
`docs/reviews/2026-12-04-engine-diff-57.md` (partial, no verdict; I checked each of its
findings myself); `docs/reviews/2026-12-12-performance-engine.md`, `…-recheck.md`,
`…-recheck2.md` (from the working tree, it was committed after `084c8c44`),
`…-performance-engine-response.md`.

Engine code at the commit, read line by line:

- `in_memory_graph.rs` 1-560 (node state, claims, `publish_outcome_of_claim`,
  `wait_for_outcome_noting`).
- `environment.rs` 1-420, 560-1200 (`lookup_deferring`, `complete_deferred`,
  `lookup_or_defer`, `process_dep_value`, `batch_prefetch`).
- `evaluator.rs` 2395-5500 (`eval_dep`, `compute_claimed`, `evaluate_node_once`,
  `maybe_handle_dirty_node`, `register_pending_deps`, `register_done_deps`,
  `take_unstarted_claim`, `release_deferred_claims`, `remove_undone_newly_requested_deps`,
  `resolve`, `set_error`, `commit_and_get_parents`, both signal functions, `wait_for`,
  `find_cycle`, `register_deferred_deps`, `eval_registered_deps`, `eval_keys`, `eval_batch`,
  `bubble_error_up`, `never_evaluated`), and the hunks of `wrap_crash`, `is_java_error` and the
  cycle-detector hook.
- `incremental_in_memory_node_entry.rs` 180-480, 552-665; `dirty_building_state.rs`
  (`signal_dep`, `forget_signal_of_taken_back_dep`, `is_ready`);
  `short_circuiting_cycle_detector.rs` in full against Java
  `ShortCircuitingCycleDetector.java`; `graph_traversing_helper.rs` in full against Java
  `GraphTraversingHelper.java:37-122`.
- Diffs of `abstract_in_memory_node_entry.rs`, `in_memory_node_entry.rs`,
  `non_incremental_in_memory_node_entry.rs`, `reverse_deps_utility.rs`, `version.rs`,
  `walkable_graph.rs`, `value_with_metadata.rs`, `simple_cycle_detector.rs`, `progress.rs`
  (the `ConcurrentSet` counter), `tests/not_ported.rs`.
- `tests/deferring_lookup_test.rs` 802-1455 (the tests of D-1, the two `Reset` cases, F-2,
  F-3, F-4, F-7).
- Callers of the deferring lookup outside the crate: the loops of
  `blaze_sky_analysis/src/producers/dependency_map_producer.rs:320-345` and
  `configured_target_and_data_producer.rs:323-352`; the others by `grep` only.

Java read: `AbstractParallelEvaluator.java` 280-372, 405-800, 925-1140;
`SkyFunctionEnvironment.java` 840-935; `IncrementalInMemoryNodeEntry.java` 225-300;
`ReverseDepsUtility.java` 180-400; `ParallelEvaluatorContext.java` 100-131;
`ErrorInfo.java` 131-161; `GraphTraversingHelper.java`.

Not read, or only skimmed (section 6 says what that leaves open).

## Probes

Checkpoint binary `~/.cache/blaze/work/root-runs/blaze-084c8c4`, oracle Bazel 9.3.2. One
workspace and one output base per side under `~/.cache/blaze/work/review-engine-diff-57b/`
(`ws-blaze`, `ws-oracle`, `ur-blaze`, `ur-oracle`), every server with `--max_idle_secs=60`,
builds with `--jobs=4 --nobuild`, each set under
`systemd-run --user --collect --wait -p MemoryMax=12G -p MemorySwapMax=0`, `shutdown` after
each set. No server of mine is alive (checked with `ps` at 22:06). Scripts:
`~/.cache/blaze/work/review-engine-diff-57b/bin/{probe.sh,order.sh,loud.sh}` (each prints usage
with `help`; they are under my work directory because a reviewer writes one file in the
repository). Outputs: `…/out/<side>/<set>/`. The fixture is the one of the review of
2026-12-04 (`race`: one target that throws in a failing native transition, 200 targets that
defer 300 deps) plus packages `cyc`, `race2` to `race5` that I added.

| Set | Runs | Result |
|---|---|---|
| `race`: `build //race:all`, no `-k`, new configuration each run | Blaze daemon 30, Blaze one process 30, oracle 6 | all exit 1; the stderr of all 66 runs is the same text after normalising paths, times and the configuration hash; no crash text |
| `basic`: cycle without `-k`, cycle with `-k`, cycle plus other roots, self edge, errors under `-k`, a root with 300 failing deps | 11 steps per side, 3 sides | daemon: 8 steps same text as the oracle, 2 steps under `-k` the same lines in another order (independent roots), 1 step (300 failing deps, no `-k`) names another of the 300 as first error. One process: the same, except that it has no "discarding analysis cache" warning and no cached cycle error from the step before (step `c3`); the cold cycle step `c6` is the oracle's text. No crash text |
| `order`: which error wins without `-k`, `--loading_phase_threads=1`, 6 cases, 3 rounds | 18 steps per side | the winner changes from round to round on the oracle too (`n2`, `n1`, `n0`; `d1002`, `d1001`, `d1002`), so it is a race in Java and no deviation can be read from it |
| `inc`: 300 cached errors (committed under `-k`), then per round a file the glob does not match is added (the errors are verified clean) and fresh targets are built without `-k`, among them one that throws with the 300 deps deferred | Blaze daemon 630 rounds in five target mixes, oracle 30 | all exit 1, no crash text. Oracle: the thrower's error wins 29 of 30. Blaze, first mix: the thrower wins 24 of 30, a cached error 6 of 30 |
| `loud`: the same with 8 cached errors and a slow failing transition | Blaze daemon 36 rounds, oracle 6 | all exit 1, no crash text. Both sides replay 1 to 8 of the cached errors in one build without `-k` (oracle: 8, 8, 4, 4, 1, 1) |

What the probes do and do not show: Blaze's results, error texts and cycle reports are the
oracle's on these inputs, in one process and in daemon mode. They did not reproduce NEW-1 in
666 incremental rounds; its window is tens of microseconds per build (section 3), so the count
says little about it.

## 1. The findings of the two reviews of 2026-12-04

| Finding | State at `084c8c44` | Evidence |
|---|---|---|
| D-1 (S1, blocking): the take-back of a registration races the dep's commit | **Repaired for the schedules it named, and wrong for one state it does not handle: NEW-1.** | `remove_undone_newly_requested_deps` (`evaluator.rs:3747-3862`) now selects by what the function saw (`requested`, 3754-3766), not by the dep's doneness now, and handles four states under the dep's lock: an unstarted claim (3779-3795), in flight and not committed (3811-3816, the `Remove` is under the lock `set_value` consolidates under), an old dep's `CHECK` (3821-3829), committed (3834-3851: it waits for the outcome, which `compute_claimed` publishes after the signals, then takes one signal back). `throw_without_keep_going_takes_back_a_deferred_dep_another_thread_finished` (`tests/deferring_lookup_test.rs:933`) forces the window with a listener hold, with and without edges. The committed case assumes that a done dep signalled the node (3840-3842). A dep that is marked clean with an error without keep_going does not signal: NEW-1 |
| D-2 (S2): a failing informee loses the deferred deps | Repaired | `environment.rs:694-700`: the informee runs before `std::mem::take(&mut self.st.deferred)`; `blocks` reads the nodes' doneness |
| D-3 (S2): `Reset` and restart with deps deferred | Repaired (both halves need rewinding) | `Reset`: `evaluator.rs:2841-2867` takes the deferred registrations back (`only_deferred`, claims kept) before `has_unsignaled_deps`. Restart: the F-4 row |
| D-4 (S4) | Accepted as answered | The enqueue is under the dep's lock, so there is no window. `restart_requested_with_a_dep_deferred` asserts only `runs("p") >= 2` (S4) |
| F-1: `remove_reverse_dep` on a done entry without edges | Repaired | `evaluator.rs:3849`: `keeps_edges() \|\| !is_done()`; Java `NonIncrementalInMemoryNodeEntry.java:62, :175` |
| F-2: claims released before the node knows whether it runs again | Repaired | The three calls pass `keep_unstarted_claims = true` (2853, 3967, 4111); `evaluate_node_once` releases after the restart decision (2906-2961) |
| F-3: a second `CHECK` on an old dep | Repaired | `take_back_check` (`incremental_in_memory_node_entry.rs:351-374`, with a `// PORT:` note), used at 3785 and 3821 |
| F-4: restart exit with deps deferred | Repaired | `evaluator.rs:2869-2901` evaluates the registered deps before the function runs again |
| F-5: error bubbling through a requester that took its dep back | Repaired by the filter at `evaluator.rs:5285-5291`; the residual the owner names stays open, S2, and I could not reach it without rewinding | Every evaluator of a dep D is a root request or works for a registered requester whose function is blocked until D ends. After D's error `aborting` is set, the throw path returns at 3941 before any take-back, and the child-error take-back selects `Pending` entries only. So "every requester took D back and D is not a root" needs a requester that runs again, which is a `Reset` |
| F-6: untracked files | Resolved | The files are in the commit |
| F-7: the take-back waits for an old dep another thread evaluates | Repaired | `evaluator.rs:3821-3829`: `take_back_check` and no wait. Java allows the `REMOVE` of a reverse dep that is not new on a dirty entry (`ReverseDepsUtility.java` consolidation, `!allRdepsAreNew`), so the dep's later commit is consistent |

## 2. The open items

All three need action rewinding. `Reset` is produced only by
`blaze_sky_exec/src/rewinding/action_rewind_strategy.rs` (580, 692, 717, 746);
`set_restart_requested(true)` only on rewound-dep paths (`environment.rs:951`,
`evaluator.rs:3600, 4844, 4860`); a done node becomes not done inside an evaluation only in
`dirty_rewind_graph_and_reset_entry`. The input that reaches them is a build that loses an
action input and rewinds (remote or build-without-the-bytes execution); neither corpus project
does that. None of them blocks this checkpoint. Each must be closed before rewinding is
claimed to work.

| Item | Reachable without rewinding | Input | Rank | Blocks |
|---|---|---|---|---|
| OPEN-1: the take-back misses the signal of a dep that signalled and was then rewound | No | a function with a deferred dep that another node rewinds after it signalled; the deferring callers request no rewindable keys today | S2 | No |
| N-5: the restart on `DoneKind::Rewound` does not check that the node's other deps signalled | No (`Rewound` only) | as above | S2 | No |
| O-2: a waiter registered under one claim is woken by another claim's publication before the first claim's signal | No | a dep rewound between its `set_value` and its signal to the waiter | S2 | No |

### O-2: the test

The test the re-check names decides it: it forces the one order in question and has two
distinguishable outcomes. Steps, precise enough to write:

1. Graph with edges, `keep_going = true` as in the N-2 tests, at least four threads. Keys:
   `k`, whose function counts its runs and returns `k1`, then `k2`. Roots `w`, `x`, `p`.
2. `w` requests `k` with a blocking request. Its thread, A, computes `k` (first claim).
3. `x` waits on a latch that `k`'s function sets when it starts, then requests `k`. It
   registers while A's claim is in flight (`ALREADY_EVALUATING`) and parks in `wait_for`.
   `k`'s function waits on a second latch that the test sets when `x`'s registration is seen
   (listener on `k`, `AddReverseDep`, `After`, context `x`), so `x` is always a reverse dep at
   A's commit.
4. A graph listener on key `x`, event `Signal`, order `Before`, context `k`, first occurrence
   only: it sets `signal_held`, then blocks until `second_published` is set or five seconds
   pass (a timeout fails the test with a message; it must not hang). A is now between
   `set_value(k)` and `signal_dep(x)`, and has not published its outcome.
5. `p` waits for `signal_held`, requests `k` (done, `k1`), and returns a `Reset` whose rewind
   graph is `p -> k`. On its second run it requests `k` again: its thread, C, claims `k`
   (second claim), computes `k2`, commits and publishes. `second_published` is set by
   `after_publish_for_testing` for `k` on a thread other than A (or, if that hook cannot tell
   the thread, by `p`'s second run after its request of `k` returned).
6. Expected, as Java: no crash; `k`'s function ran twice; `w` holds `k1`, `p` holds `k2`, `x`
   holds `k2`; no `IllegalStateException` in the result or on any thread.
7. By reading, `084c8c44` fails it: `x` wakes on C's publication, C's commit does not signal
   `x` (its reverse dep was consolidated at A's `set_value` and is not new for the second
   claim), and `x` commits with `k` unsignalled: `Has unsignaled deps`
   (`incremental_in_memory_node_entry.rs:224-229`); or A's held signal arrives at a done `x`
   (`Value must not be done in signalDep`). If step 5 cannot claim `k` while A is held (the
   first claim still owns the node), the test shows that instead, and O-2 is closed as not
   reachable; either result decides it.

## 3. New findings

### NEW-1 (S1, blocking): the take-back takes back a signal that was never sent

**Where.** `evaluator.rs:3834-3843`, in `remove_undone_newly_requested_deps`:

```rust
let in_flight = !dep_state.has_outcome() && dep_state.owner().is_some();
drop(dep_state);
if in_flight { let _ = self.wait_for(dep, &dep_node, Some(sky_key)); }
let mut dep_state = dep_node.lock();
if dep_state.entry.is_done() {
    // It signalled the node once (at its commit, or at the registration).
    signals_to_take_back += 1;
}
```

and `evaluator.rs:3856-3858`, which calls `forget_signal_of_taken_back_dep` once per counted
dep (`dirty_building_state.rs:333-336`, `check_state!(self.signaled_deps > 0, "no signal to
take back")`).

**Why the comment is false.** A dirty node whose deps are unchanged is marked clean
(`maybe_handle_dirty_node`, `evaluator.rs:3358-3401`). If it holds an error and the build has
no keep_going, the function returns at 3385-3398 before `signal_parents_and_enqueue_if_ready`
(3399). That is Java: `AbstractParallelEvaluator.java:347-372`, where lines 365-368 return or
throw before line 370. So this dep becomes done and signals no parent. In Java nothing counts
on that signal: the requester either registered after its function returned and waits for
ever in an aborting evaluation, or it threw first and never registered
(`SkyFunctionEnvironment.java:854`, `AbstractParallelEvaluator.java:966-975`). Here the
requester registered at the request, and the take-back counts a signal for every dep it finds
done.

**Schedule A (the function throws), two threads, no keep_going, an incremental build.**
`D` is a node with a cached error whose inputs were invalidated and re-evaluate to equal
values. `N` is a fresh node (for example a target that did not finish in the last build).

1. Thread A claims `D` and is in its dirty check.
2. Thread B runs `N`'s function. It requests `D` with `lookup_deferring`: `D` is in flight, so
   `N` registers as its reverse dep (`ALREADY_EVALUATING`) and its `requested` entry is
   `Pending`.
3. A: `mark_clean` (`D` is done, `N` is in the returned reverse deps), then replays `D`'s
   events (3375).
4. B: `N`'s function throws its own error. `resolve` reads `aborting` at 3941: not set yet.
   It calls the take-back (3967).
5. A: `prevent_new_evaluations` (3386), records the failure, returns. `compute_claimed`
   publishes `D`'s outcome.
6. B, in the take-back: `D` is done, so `committed_or_ended` (3811); it waits for A's
   publication (3836); `D` is done, so one signal is counted (3842); line 3857 takes it from
   `N`.

Java in the same order: `N` never registered `D`; it commits its error and is the first error.

**Schedule B (a dep error, no abort check on the path).** The callers return `None` with deps
deferred when a lookup of the same pass met a dep error
(`dependency_map_producer.rs:330-336`, `configured_target_and_data_producer.rs:338-344`).
`resolve` then takes the deferred deps back at 4107-4111 without reading `aborting`. So: `D1`
and `D2` hold cached errors and are in their dirty checks on other threads; `N`'s lookup
registers with `D1` (not done yet); both are marked clean; the same lookup reaches `D2`, which
is done with an error; the function returns `None`; the take-back finds `D1` done and counts a
signal `D1` never sent. The same holds for a dep of the last build (the `CHECK` case): 3811
is true, so the branch at 3821 is not taken.

**Effect.** One of three, by what `N` had when it ended:

- `N` has no signalled dep (a fresh node whose other deps were all done at the request and
  are still pending registration): `IllegalStateException: no signal to take back`
  (`dirty_building_state.rs:334`). A crash where Java reports the build's error.
- `N` has signalled deps and pending done deps (schedule A):
  `register_pending_deps` never sees the node ready because the count is one low, and
  `check_state!(self_signalled || dirty_dep_found)` fails at `evaluator.rs:3885-3890`. A crash.
- Otherwise the count is one low on a node that is not committed in this evaluation (after
  the wait `aborting` is set, so `prevent_new_evaluations` at the fail-fast step is false).
  Silent, and the node is deleted at the next evaluation.

**Input.** No rewinding. An incremental build without `-k` in which a cached error is verified
clean (a build that failed before, then a change that leaves the failing node's inputs equal:
a file added to a globbed directory that the glob does not match, a file saved unchanged)
while another node that deferred that dep fails on its own or meets a second error. The
window is from the dep's `mark_clean` to the first-error thread's `prevent_new_evaluations`
(schedule A: the replay of the dep's stored events lies in it), or the part of one lookup
pass between two such deps (schedule B). Tens of microseconds per build.

**Probe.** Sets `inc` and `loud` above build this input 666 times on the checkpoint binary:
no crash. The first mix shows both orders happen on the same input (the thrower's error wins
24 of 30 rounds, a cached error 6 of 30), so the window lies between two outcomes that both
occur; I did not hit it. The finding stands on the reading. Rank S1: a panic on valid input,
found by the schedule the brief asks for, and it is the state D-1's repair leaves out; D-1
was S1 and blocking, and its repair is the code that makes the wrong count.

**A test that decides it** (unit test, graph with edges; also the edgeless graph if the
verified-clean path exists there):

1. First evaluation, `keep_going = true`: `d` requests leaf `l` and throws. `d`'s error is
   committed.
2. Invalidate `l`; its function returns an equal value, so `d` will be verified clean.
3. Second evaluation, `keep_going = false`, three threads, roots `w` and `n`. `w` requests
   `d` with a blocking request, so `w`'s thread does `d`'s dirty check (it evaluates `l`).
4. `l`'s function sets `d_in_flight` and then waits for `n_registered`.
5. `n`'s function waits for `d_in_flight`, calls `lookup_deferring(&[d])` (`n` registers,
   entry `Pending`), sets `n_registered`, waits for `d_marked`, then throws a plain
   (not catastrophic) exception. `n` requests nothing else.
6. Listener on `d`, `MarkClean`, `After`: sets `d_marked`, then sleeps 300 ms (as the D-1 test
   holds its window; it cannot wait for the take-back, which waits for this thread).
7. Expected, as Java: the evaluation ends with an error and no `IllegalStateException`. On
   `084c8c44`, by reading: `no signal to take back` on `n`'s thread.
8. Variant for the second effect: `n` first requests a done key `c` with a blocking request
   in an earlier group and a done key `c2` in the throwing run.

**What the repair must hold.** A signal is taken back only if it was sent. The engine knows
which case it is at the dep's end (the two returns at `evaluator.rs:3386-3398` are the only
normal-evaluation ends I found where a node becomes done and its parents are not signalled:
the fail-fast commit signals the parents that are not done, `signal_parents_on_abort`,
`ParallelEvaluatorContext.java:108-118`; a throw that is not the first error does not commit;
the cycle detectors run after the threads end). The comment at 3841 and the doc comment at
3727-3728 must then say so.

### NEW-2 (S2): `ErrorInfoValue.equals` is now live and compares more than Java

`value_with_metadata.rs` (the hunk that replaces `unported!("ErrorInfoValue.equals")`) calls
`*a.error_info == *b.error_info`. `ErrorInfo::eq` (`error_info.rs:29-53`, not in this diff)
compares the exceptions' `Debug` text for Java's class comparison (`ErrorInfo.java:145-156`
compares class and message only). A derived `Debug` prints every field, so two errors of the
same type and message with another field value are unequal here and equal in Java. The
deviation is on the safe side (no change pruning where Java prunes) and its note says what it
does; it is masked today because nothing observable depends on pruning an error node. Not
blocking.

### S4

- `evaluator.rs:3796-3810`: `keep_unstarted_claims` is `true` at all three call sites (2853,
  3967, 4111), so this branch is dead code. Remove the parameter or say which caller will
  pass `false`.
- `lib.rs:128-144`, "Not ported": still lists `SkyframeLookupResult.queryDep` (:135) and
  `ShortCircuitingCycleDetector` (:140). Both are ported at the commit
  (`environment.rs:1253`, `short_circuiting_cycle_detector.rs`).
- `walkable_graph.rs:47` and `:121`, `visit_value_and_direct_deps`: no Java counterpart and no
  `// PORT:` note. The `Evaluator` implementation calls the visitor while it holds the node's
  lock; the note should say that the visitor must not touch the graph.
- `evaluator.rs:5700`, `is_java_error`: decides by the message text ending in `Error`. It only
  shapes a crash message; say so in a `// PORT:` note.
- `tests/deferring_lookup_test.rs`, `restart_requested_with_a_dep_deferred`: asserts
  `runs("p") >= 2`; the exact count is known.

### Observation, no finding

Without `-k` the checkpoint replayed up to 29 cached errors in one build (set `inc`, first
round). I checked this against the oracle before ranking it: the oracle replays 8 of 8 in the
same situation (set `loud`), and Java's branch replays before it asks to stop
(`AbstractParallelEvaluator.java:347-368`). It is Java's behaviour.

## 4. Answers to the brief's questions

1. The per-finding table is section 1.
2. Does the deferring lookup give Java's observable behaviour? Yes on every path I traced and
   every input I probed, except NEW-1. In detail:
   - Dep set and order: a deferred dep is in the group of its request; on a throw without
     keep_going the deps that were not done when read leave the node
     (`SkyFunctionEnvironment.java:854`); a dep of the last build keeps its reverse dep, as in
     Java.
   - Which error wins without `-k`: the first to call `prevent_new_evaluations`; a deferred
     dep that fails on another thread reads as aborted to the restart
     (`entry_seen_in_normal_evaluation`), since `aborting` is set before the error is
     committed. The winner is a race in Java too (set `order`).
   - Error timing: a throw with deps deferred is committed at once without keep_going; with
     keep_going the callers complete the deferred deps first
     (`AbstractParallelEvaluator.java:482-487`), and any other exit with deps deferred is a
     `check_state!` (`evaluator.rs:2906-2961`).
   - Cycles: a cycle through a deferred dep is found on the inline path and across threads
     (`find_cycle`, `eval_batch`'s `closes_cycle`); the probes' cycle reports are the
     oracle's text with and without `-k`, cold and cached.
   - Events and errors under `-k`: the same lines as the oracle; the order differs only
     between independent roots.
3. Schedules with two or more threads. One that panics without rewinding: NEW-1. With
   rewinding: OPEN-1, N-5 and O-2 as ranked. I found no deadlock (the take-back holds no lock
   while it waits, and the outcome it waits for is published by a thread that waits for
   nothing), no double signal, and no stale value published.
4. Notes and markers. The two Blaze-only helpers of the repair carry `// PORT:` notes
   (`forget_signal_of_taken_back_dep`, `take_back_check`); the S4 list names what lacks one.
   `unported!` in non-test engine code: `dump.rs:93, :398`,
   `abstract_in_memory_node_entry.rs:212` (`addExternalDep`), `environment.rs:449`
   (`registerDependencies`), `:458` (`getState`), `:466` (`dependOnFuture`). All fail loudly
   and name the Java method. `unimplemented!` is in tests only.

## 5. Interaction of the two layers

The outcome publication the take-back waits for (`publish_outcome_of_claim`,
`in_memory_graph.rs:501-515`, one lock hold) is the performance layer's; the wait is correct
against it for a committed dep. `eval_registered_deps` uses `eval_batch` and the pooled
helpers: the parent's wait is recorded before the helpers start, and a chunk that closes a
cycle is evaluated inline. I found no fault there for deferred deps.

## 6. Not covered

- Not read: the diffs of `dump.rs` and `grouped_deps.rs`; `in_memory_graph.rs` 560-840;
  `tests.rs`, `tests/engine_test.rs`, `tests/parallel_evaluator_test.rs` and
  `tests/rewinding_evaluator_test.rs` beyond what the re-checks read; the stall gate
  (`stall_until_go_ahead`) with deps deferred. These are the performance layer and its tests,
  which the three reviews of 2026-12-12 cover; I did not check that coverage line by line.
- Callers: I read two of the seven loops that call `complete_deferred`.
- No test was run by me (a reviewer runs no Cargo). Every "by reading" above is that.
- NEW-1 has no reproduction.

## Verdict

**STOP**, bound to `084c8c44`.

Blocking: **NEW-1** (S1), `evaluator.rs:3834-3843` and `:3856-3858`: the take-back of a
deferred dep counts a signal for a dep that was marked clean with an error without
keep_going and never signalled (`evaluator.rs:3385-3398`,
`AbstractParallelEvaluator.java:365-370`).

Not blocking: NEW-2 (S2), the S4 list, OPEN-1, N-5 and O-2 (S2, rewinding only), the residual
of F-5 (S2).
