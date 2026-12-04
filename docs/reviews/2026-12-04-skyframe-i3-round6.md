# Review, round 6: the stall gate after the fix of R5-1

Reviewer role: read-only reviewer (Fable 5.2), 2026-12-04. Commit under review: **8a38014**
(checkpoint 55), read with `git show` (the working tree was read for one file only, on root's
instruction: `skymeld_parallelism_test.rs`). Binary: `~/.cache/blaze/work/root-runs/blaze-8a38014`
in server mode (`BLAZE_SERVER_MODE=daemon`); `blaze-5611029` (checkpoint 53) for comparison;
oracle `bazel-9.3.2-linux-x86_64`. Round 5: `2026-12-03-skyframe-i3-round5.md`; response:
`2026-12-03-skyframe-i3-round5-response.md`. `ev:` = `crates/blaze_skyframe/src/evaluator.rs` at
the commit. No Cargo.

## Verdict

**PASS for the stall gate at 8a38014.** R5-1 is fixed at the default overlap and at every size
where checkpoint 53 was parallel; the drainer deadlock stays closed (82 builds on two cores,
no hang; no liveness hole found by reading).

Not blocking, but root should rule on it knowingly: **R6-1** (S1 by its effect). Below the
default overlap, a build with about 56 or more top-level targets still runs the actions under a
shared dependency one at a time (24.6 s against 3.3 s on the oracle). I do not block on it
because checkpoint 53 does the same (it is not from this change), it needs a non-default
`--experimental_skymeld_analysis_overlap_percentage`, and it is the effect of R5-3, which root
ruled open until the restart model. The ruling was made on thread counts; this is its cost in
wall time.

Counts: S1 1 (R6-1, open), S2 3 (R6-2, R6-3, P2-3), S3 3, S4 2.

## 1. R5-1

### Timing table

Round 5's workspace (24 genrules of `sleep 1`, `L` reading them, `r0..r119` reading `L`), a
warm-up build, `clean` before each build, `--jobs=8` unless said. Wall time of the client;
peak threads of the server process (all threads, sampled every 50 ms). The machine was loaded
by other agents (load average 18 to 53), so times are 0.5 to 2 s above round 5's on all sides.
The reviewed binary ran the table twice.

| Top-level targets, overlap | oracle | `blaze-5611029` (53) | `blaze-8a38014`, run 1 | run 2 | threads (55; 53) |
| --- | --- | --- | --- | --- | --- |
| 1, default | 3.8 s | 3.9 s | 5.3 s | 5.0 s | 68, 58; 58 |
| 2 | 3.8 | 3.8 | 6.0 | 5.4 | 63, 70; 44 |
| 4 | 3.9 | 4.3 | 5.3 | 4.8 | 38, 37; 35 |
| 10 | 4.0 | 3.9 | 5.3 | 4.2 | 66, 59; 77 |
| 30 | 4.1 | 4.1 | 5.7 | 4.1 | 68, 40; 42 |
| 60 | 5.2 | 4.9 | 7.5 | 5.0 | 59, 40; 40 |
| 120 | 4.6, 4.6 | 4.9, 4.6 | 9.3, 7.1 | 4.8, 5.2 | 48 to 67; 56 to 66 |
| 30, overlap 0 | 3.6 | 3.9 | 5.7 | 4.2 | 88, 63; 62 |
| 30, overlap 50 | 4.8 | 4.2 | 6.4 | 4.1 | 54, 56; 54 |
| 120, `--jobs=2` | 18.4 | 15.3 | 14.4 | | 60; 58 |
| 120, `--jobs=16` | 7.8, 8.5 | 4.5, 4.6 | 3.6, 4.1 | | 64, 68; 64, 63 |
| **120, overlap 0** | **4.9, 3.3** | **27.6, 25.4** | **26.5, 24.7** | **27.3** | 137 to 143; 140, 142 |

Run 1 of the reviewed binary was the first series of the session, at the highest load; its
7 to 9 s for 60 and 120 targets did not repeat (run 2, and 3.6 s at `--jobs=16` in between).
No run at the default overlap is near the 24.5 s of checkpoint 54. Every build exit 0 with all
outputs. R5-1 as round 5 measured it is fixed.

The last row and these, from a second series (`par0`, `par0b`), are R6-1:

| Top-level targets, overlap | oracle | `blaze-5611029` | `blaze-8a38014` (threads) |
| --- | --- | --- | --- |
| 40, 0 | | 3.5 s | 4.0 s (76) |
| 50, 0 | | 3.5 | 6.8 (74) |
| 56, 0 | | 24.6 | 4.7 (85) |
| 60, 0 | 3.3 s | 24.9 | 24.6 (83) |
| 80, 0 | 3.4 | 26.1 | 24.6 (97) |
| 120, 50 | 3.3 | 26.5 | 24.7 (90) |
| 60, 50 | | 3.5 | 3.7 (69) |
| 120, 99 | | 3.6 | 3.6 (41) |

### The fix, by reading

- **Reservation given back** (`ev:1749-1774`): one forced reservation per requested worker,
  released by the `Reserved` guard in the thread, or by the caller if the spawn fails (the
  closure, and so the guard, never exists then). No double release; the final
  `release_threads(workers)` (`ev:1839`) covers only the first workers. Correct.
- **Who asks** (`ev:1893`, `ev:1864`): a `Gate` park always; a `Node` or `Join` park and a
  thread's end only with `running == 0` and no parked thread's condition met.
- **Liveness, enumerated.** `running` falls only in `park` and `thread_exited`; both make the
  check under the activity lock after the fall.
  - `Gate` park (`ev:2091`): asks whenever roots are queued.
  - `Node` park (`ev:4178`): asks if it was the last running thread and no parked thread can
    go on. The parker is in `parked` before the check, so a node that already has its outcome
    counts as "met" and the thread runs again by itself.
  - `Join` of a deep-key thread (`ev:2327`): the child is counted before the park
    (`ev:2312`), so `running` stays above 0; the child's own parks and end make the check.
  - `Join` of batch helpers (`ev:4505`): if the helpers have ended, the count is 0 and the
    condition is met; otherwise they are counted.
  - Thread end (`ev:1855-1866`): the joiner's count falls under the same lock before the
    check, so a joiner whose last thread just ended is "met". A root worker ends only with
    the queue empty.
  - A state "roots queued, nothing running, no request" needs a transition to `running == 0`
    that saw a met condition whose thread then does not run. Each met condition wakes its
    thread without help (the gate's wait polls and is notified; an outcome is published with
    a notify, `seen` is set under the node's lock; a join returns), and that thread's next
    park or end makes the check again. I found no such state.
- **Lost or doubled.** Not lost: the request raises the workers' count and the request
  counter under the count's lock (`ev:1914-1917`); the evaluating thread reads the counter
  under that lock before each wait (`ev:1801`) and cannot leave the loop while the count is
  above 0. Doubled: only `Gate` parks ask without the `running == 0` test, one worker per
  stalled key, as intended (this is R5-3); a non-gate request sets `running` to 1, so a second
  one cannot follow it.
- **Lock order.** Activity, then root queue (a temporary, dropped before the next lock), then
  the workers' count (`ev:1906-1917`). The evaluating thread drops the count's lock before it
  spawns (`ev:1803`) and takes count and activity one after the other, never nested
  (`ev:1777-1783`, `ev:1808-1809`); the `RootWorker` guard takes only the count; `ThreadExit`
  is dropped before it. `describe` uses `try_lock`. No inversion found.
- **Counted before the worker exists.** Spawn fails: the count and `running` are taken back
  (`ev:1808-1809`), then the evaluation crashes. `thread_exited` there can ask again before
  `note_crash` sets the abort, so the evaluating thread may retry the spawn a few times until
  the gate's waiters wake on the abort and drain the queue; bounded, and a retry that works
  is harmless. Interrupt between request and spawn: the worker is still started, takes a
  permit and drains the queue under the interrupt. No stuck count found. No test injects a
  spawn failure on this path (S3).

## 2. The deadlock

Round 5's sequences with this binary, `taskset -c 0,1`, `--jobs=2`, one server per sequence,
240 s limit per build:

| Seq | What | Result |
| --- | --- | --- |
| ha0, ha50 | 59 interdependent targets with `--aspects`, after `clean`; 10 builds each | no hang. 19 exit 0, lines equal to round 5's record; 1 (ha50, third build) died at `evaluator.rs:3459` on a `rules_java` toolchain target: the known race, not the gate |
| hb0, hb50 | the same with `test`; 10 each | no hang, 20 of 20, equal to round 5's record |
| hc0, hc50 | kept graph, 21 builds each | no hang; equal to round 5's record line for line, including the builds that exit 37 with a reused invocation id (as the oracle does) |

82 builds, longest 18 s. The oracle was not rerun for these: Blaze's lines are the same as in
round 5, which compared them with the oracle.

By reading: the deadlock of 2026-12-03 21:59 came from a helper joined by the stalled thread,
which holds claims. That is unchanged by this fix: requested workers are started and joined
by the evaluating thread only (`ev:1797-1837`). The narrower rule changes when a worker is
asked for, not who waits for it; the case the old fix needed (a root behind a root that waits
for a stalled thread's key) is the `running == 0` branch of the `Node` park. Not reopened.

## 3. The tests

- `parked_roots_leave_the_batch_helpers_their_threads` (`tests/stall_gate_test.rs:760`). It
  builds what it claims: gate open, 30 roots on one key, 4 permits, cap 8, a two-leaf batch
  with a rendezvous. On the new code both assertions hold by construction (no request while
  `running > 0`; 4 reserved under a cap of 8). On the old code the thread-count assertion
  fails as the response says (every parked root asks for a worker). The second assertion is
  weaker than it reads: `Shared` goes on when four root functions have been entered, not when
  three have parked, so on the old code it could meet its helper before the cap is used up;
  the first assertion carries the test. Gap (S3): the gate is open, so no worker is ever
  requested, and the other half of the fix, the reservation given back by a requested worker,
  has no test.
- `skymeld_parallelism_test.rs` at the commit: **cannot fail on the regression** (R6-3). The
  bound is three times the one-target time. By the implementer's figure each fixture build
  after `clean` costs about 8 s besides the sleeps, so one target takes about 11 s, the bound
  is about 33 s, and the serial build takes about 8 + 24 = 32 s. (I cannot run it; the commit
  already has `--local_resources=cpu=8`, only the bound differs from the working tree.)
- The working tree's bound, one-target time plus 12 s: it can fail. The serial build adds
  21 s to the one-target time, 9 s over the bound, and a slow one-target build only loosens
  the bound by its own noise. Against load it is safe enough: the largest difference I saw
  between 120 targets and one target under load 40 to 50 was 4 s. Two limits: the overlap-0
  test stops at 30 targets, where the build is parallel; with 60 it would show R6-1. And it
  still rests on a fixed cost that is the same in both builds, which is true only while both
  follow `clean`.

## 4. The other round 5 items

| Item | State |
| --- | --- |
| R5-2 (debug print) | **Fixed.** No `EXEC6DEBUG` in the commit; no `eprintln!`, `println!` or `dbg!` in the product sources of `blaze_skyframe`, `blaze_sky_exec`, `blaze_buildtool`; one in `blaze_sky_top` (`incremental.rs:167`), behind `BLAZE_INCREMENTAL_DEBUG`, older than round 5 |
| R5-3 (threads above the cap) | **Open by agreement**, with the cheap part done: at the default overlap 120 targets peak at 48 to 67 threads (146 at checkpoint 54; 56 to 66 at 53). Below 100 one thread per stalled key remains (137 to 143 for 120 targets). Its cost in time is R6-1 |
| R5-4 (watchdog) | **Fixed**, by reading: a running thread counts as progress (`ev:2107`), so the watchdog can fire only with `running == 0` and no quiescence, a state the accounting rules out. The new test is as described. It follows that a thread counted running but blocked outside the evaluator would now hang without the crash; I found no such wait in `blaze_skyframe` (functions not read) |
| P2-3 | **Open**, unchanged (`crates/blaze_runtime/src/commands/bep.rs:486-494`); with root |
| Test for P2-2 | **Not addressed** (the response says so) |

## Findings

### S1

- **R6-1 (not blocking; not from this change). Below the default overlap, about 56 or more
  top-level targets run the actions under a shared dependency one at a time.** Round 5's
  workspace, after `clean`:
  `build --jobs=8 --experimental_skymeld_analysis_overlap_percentage=0 //par:r0 ... //par:r59`
  takes 24.6 s (oracle 3.3 s); 120 targets at 50 take 24.7 s (oracle 3.3 s). Checkpoint 53
  takes 24.6 to 27.6 s on the same commands (its threshold is 56 targets, here 60). Cause by
  reading: each stalled completion key holds a thread reserved against the cap of 64 until
  the go-ahead and for the rest of its root (`ev:1757`, `ev:1893`); after the go-ahead more
  than 64 threads are reserved, so `eval_batch` gets no helper (`ev:4409-4422`) and runs the
  batch inline. The response's table shows only 30 targets at overlap 0. A cheap mitigation
  may exist (the threads over the cap exist either way; refusing a batch its helpers saves at
  most `--jobs` threads); whether to take it before the gate is deleted is root's ruling.

### S2

- **R6-2 (pre-existing). Queued roots wait while root workers are parked on a node that one
  thread computes.** One genrule `x` of `sleep 12`, `a0..a7` reading it, `b0..b39` of
  `sleep 1`; `build --jobs=8 //st:a0 ... //st:a7 //st:b0 ... //st:b39`: Blaze 17.4 to 17.6 s
  (3 runs), checkpoint 53 17.4 s, oracle 12.1 to 14.2 s. Seven workers wait for `x` with
  `running > 0`, so no worker is asked for and the `b` roots start only after `x`. The every-park
  rule of checkpoint 54 would have covered it; the narrower rule returns to checkpoint 53's
  behaviour. With the `b` targets first the time is the same (the roots are taken `--jobs` at
  a time, each worker running its root's actions), so it is the root-per-worker model, not
  only the request rule. Goes with the restart model.
- **R6-3. The timing test at the commit cannot fail** (section 3). Fixed in the working tree
  by the new bound; to be confirmed at the commit that carries it.
- **P2-3**, open.

### S3

- No test that a requested worker gives its reservation back (a closed gate, more stalled
  keys than the cap, then a batch).
- No spawn-failure test on the requested-worker path.
- No test for P2-2's `seen` flag (from round 5).

### S4

- Stale comments name `stall_until_go_ahead` as the place where the request is counted
  (`ev:1799-1800`, `ev:2014-2015`); it is `request_root_worker_if_roots_left`.
- The response's "30 at overlap 0: 3.4 s" reads as if overlap 0 were fixed; it is fixed below
  the cap only.

## Probes

Driver: `~/.cache/blaze/work/review-i3-6/probe.py` (`help`; it loads round 5's driver with this
round's binaries and adds the sequences `partab`, `par120j2`, `par120j16`, `par0`, `par0b`,
`starve`); `times.py` prints the table from the logs; results in `res/<seq>.<side>.txt` and
`.log`. One workspace and one output root per side, one server per sequence with
`--max_idle_secs=60`, shut down at its end, one sequence at a time, each under `systemd-run`
with 8 GiB; `root-suite-5f68157` was inactive at every start (03:41 to 04:10). Output roots and
workspaces are deleted; the driver and `res/` are kept.

The crash at `evaluator.rs:3459` appeared once (ha50, above) in 82 two-core builds and in none
of the timing builds.

## Not read, not run

- `SkyFunction`s for waits of their own (the new CPU-bound semaphore in
  `ConfiguredTargetFunction` among them); `environment.rs` and the deferring lookup (its own
  review); the evaluator outside the lines cited; the bodies of the older gate tests.
- No Cargo: neither test was run by me; the negative control of the count-based test and the
  11 s of the timing fixture are the implementer's statements, checked by reading only.
- Not probed: an interrupt while a key is stalled; one process per command; R6-2 with a larger
  difference; checkpoint 54's binary on the new sequences; P2-3's sequence.
