# Response to the round 5 review of the stall gate (2026-12-03-skyframe-i3-round5.md)

Implementer: exec-6. Tree: HEAD 2afb6ae9 with the working tree of 2026-12-04 (uncommitted;
root commits). Binaries: `~/.cache/blaze/work/exec-6/sg/bin9` (blaze_skyframe test binary),
`~/.cache/blaze/work/exec-6/bin/blaze-r51` (Blaze, built before the last refinement of R5-1
below; numbers re-measured where noted).

## R5-2 (S1): the debug print

`EXEC6DEBUG` was a temporary trace of my conflict-check investigation; it was in the working
tree when 2a0c6b0 was cut and has been out of it since (checked by `diff` against the copy taken
before the trace). `grep -rn EXEC6DEBUG crates scripts` finds nothing. The only `eprintln!` left
in my files are the usage and error messages of the `blaze-build-replay` tool
(`crates/blaze_buildtool/src/bin/blaze-build-replay.rs`).

## R5-1 (S1): `--jobs` not honoured with many top-level targets

Cause, confirmed: two parts of the drainer-deadlock fix.

1. A root worker started at a parked thread's request reserved a thread against the evaluation's
   cap (`max_threads`, 64 in a Skymeld build) until the evaluation ended, also after the worker
   itself had ended.
2. Every park requested such a worker while roots were queued. At the default overlap (100) no
   key stalls, but the 120 root drivers park on the shared dependency's outcome, so each started
   another worker (146 threads), and the cap was used up by reservations of threads that no
   longer ran. The batch of the 24 `sleep 1` inputs then got no helpers and ran one at a time.

Fix (`crates/blaze_skyframe/src/evaluator.rs`, inside the present gate, no timed rule):

- A requested root worker gives its reserved thread back when it ends (`start_requested_worker`,
  a drop guard), as the old drainer's reservation ended with its thread.
- Only a stalled key's thread (a `Gate` park) asks for a root worker eagerly (as the old drainer
  did, so that the analysis of the other roots goes on beside it). Any other park, and the end of
  a thread, asks for one only when nothing can proceed: no thread runs and no parked thread's
  condition is met (`some_parked_condition_met`, the predicate the quiescence release uses), with
  roots queued. This is the liveness case the deadlock fix needed (`Root(1)` behind `Root(2)` in
  `a_handed_on_root_gets_the_stalled_key_after_its_go_ahead`). The decision is made under the
  activity lock; the request is counted as running from that moment. Lock order: activity, root
  queue, root workers' count (nothing takes the count's lock and then the activity's).

Measurements with the reviewer's sequences (`r5/probe.py`, a copy of `review-i3-5/probe.py` with
my binary, `--jobs=8`; `blaze-r51`):

| Top-level targets | 2a0c6b0 | now | oracle |
| --- | --- | --- | --- |
| 1, 2, 4, 10 | 3.4 s | 3.3 to 3.4 s | 3.2 s |
| 60 | 24.5 s | 3.5 s, 42 threads | |
| 120 | 24.5 to 24.8 s, 146 threads | 3.6 s, 42 threads | 3.6 s |
| 30 at overlap 0 | 24.5 s | 3.4 s, 66 threads | |

(30 at the default overlap took 12.5 s as the first build of the sequence's server: package
loading included; the 1-target first build of `par` takes 8.4 s.)

Tests:

- `stall_gate_test::parked_roots_leave_the_batch_helpers_their_threads` (count-based): gate
  open, 30 roots that all need one key, 4 permits, a cap of 8; asserts that at most 4 threads ran
  the roots and that the key's two batch leaves were in flight at once (a rendezvous, not a
  time). Negative control: against 2a0c6b0's blaze_skyframe (out of tree) it fails with "30
  threads ran the roots" and the leaves never meet.
- `blaze_buildtool_testing/tests/skymeld_parallelism_test.rs` (timing): the reviewer's workspace;
  1, 30 and 120 targets at the default overlap and 1 and 30 at overlap 0 must each stay under
  three times the one-target time. Passes (2 of 2).
- The deadlock check: the whole blaze_skyframe test binary 100 times on two cores
  (`taskset -c 0,1`) and 100 times at the default parallelism, with
  `--skip state_machine_test`: that module fails at the time of the runs because of the
  incremental thread's restart-model work in progress (`state.rs`, 01:04; "Evaluation of SkyKey
  failed and no dependencies were requested"), independent of the gate. Results: see the end.

## R5-3 (S2): threads above the cap

What the R5-1 fix removes: at the default overlap no worker is started for parked roots any more
(120 targets: 42 threads instead of 146), and an ended worker no longer holds a reservation.
What is left: below 100 every stalled completion key still holds its thread until the go-ahead
(1,500 targets at overlap 0: about one thread each). By root's ruling this goes with the
restart-model conversion (`docs/skyframe-restart.md`), which queues stallable keys without a
thread and deletes the gate's parked threads; no new machinery here.

## R5-4 (S2): the watchdog and a slow node

Fixed. A running thread now counts as progress: the watchdog fires only when for its whole time
no thread of the evaluation ran and no node finished although the evaluation is not quiescent,
which the exact rule rules out. Tests: `a_node_slower_than_the_watchdog_does_not_crash_the_evaluation`
(a node that takes three watchdog periods before it gives the go-ahead; both roots end with
values) and `the_watchdog_crashes_the_evaluation_and_ends_the_stalled_key` (now with the
quiescence release disabled by a per-gate test hook, the state the watchdog guards against).

## S4 items

- `within` set the process-wide watchdog for every test of the binary: the watchdog of a test is
  now a per-gate hook (`StallGate::watchdog_for_testing`); `within` still sets the process-wide
  default as a diagnostic for a hung test (it prints the activity and `eu-stack` at its timeout).

## Still open

- P2-3 (S2): the change needed in `bep.rs` is with root (the replayed `TargetCompleteEvent` must
  carry its facts as Java's event carries its `ConfiguredTargetAndData`).
- A test for the P2-2 fix (S3): not written yet.
