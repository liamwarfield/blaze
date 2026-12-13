# Re-check: the engine from checkpoint 57c to checkpoint 57d (repair of R-1, three S4)

- Role: read-only reviewer, the engine-diff role of `docs/reviews/2026-12-12-engine-diff-57c.md`.
  Model: Fable 5.2.
- Commit read: `7a016071` (checkpoint 57d). Base: `b8fa4226` (checkpoint 57c). Subject:
  `git diff b8fa4226 7a016071 -- crates/blaze_skyframe` (`error_info.rs`, `evaluator.rs`,
  `in_memory_graph.rs`, `src/tests/deferring_lookup_test.rs`).
- I read the commit, not the tree (`git show`, `git diff`, `git grep`; copies of three files of
  the commit under `~/.cache/blaze/work/review-engine-diff-57d/`). Rust line numbers are at
  `7a016071`.
- I ran no Cargo, no test and no probe, and edited nothing but this file. The owner's counts
  (lib 564 passed, 0 failed, 118 ignored; 20 of 20 under `taskset -c 0,1`) are the owner's;
  "fails without the repair" below is by reading.
- Clock (`date`): started Sun Dec 13 00:29 MST 2026, report written 00:32.
- Verdict: **PASS**, bound to `7a016071`. R-1 is repaired. No new S1, S2 or S3.

## State of the earlier findings

| Finding | State at `7a016071` |
|---|---|
| R-1 (S2) | **Repaired** (section 1) |
| S4, the kind of the N-5 return | Done (section 2); one remark |
| S4, the note of NEW-2 | Done: `error_info.rs:27-30` says the comparison is stricter and in which direction |
| S4, `committed_generation` kept after a cycle detector's commit | Done for that field (section 2); one remark |
| Residual of F-5 (S2) | Not touched by this diff; open as before |

## 1. R-1: repaired

**The repair.** The count of claims is now `NodeState::claims` (`in_memory_graph.rs:253`), not
a field of `InFlightState`. `claim` adds one for each claim that is not the continuation of an
unstarted one (`:365-367`, the same condition as before, read before `inflight_mut`);
`claim_generation` returns it (`:381-383`); `claim_signals_pending` compares it (`:406`).

**Does it survive every path.** The field is private to the module and written at two places
only: `Node::new` (`:498`, zero) and `claim` (`:366`). Nothing else can reset it:

| Path | Effect on `claims` |
|---|---|
| Publication of a commit (`publish_locked`, `gc_inflight` frees the state) | None: the field is outside the freed state. This is R-1's path |
| Rewinding (`markDirty(REWIND)`), dirtying, a `Reset` of the node | None: they act on `entry` and the snapshot |
| The next evaluation | None: the count goes on. Nothing compares a generation across evaluations (a `DeferredDep` and a `compute_claimed` frame live inside one) |
| Deletion and re-creation of the node (`graph.remove` at `evaluator.rs:978`, `:1172`, `invalidation.rs:332`, `skyfocus_support.rs:101`; `Node::new` at `in_memory_graph.rs:829`) | A new node counts from 0. All four removals run between evaluations, so no registration made under the old node is compared with the new one |

**The schedule of R-1 at this commit.** `n` registers `(false, 1)`; the claim commits,
signals `n` and publishes (state freed, `claims` stays 1); `p` rewinds `d` and claims it:
`claims` is 2. In the take-back `claim_generation() != generation` holds
(`evaluator.rs:3872`), whether the new claim is running, unstarted, or ended without a commit:
one signal is taken back, `wait_for_signals_of_claim(1)` waits for nothing (the first claim
published; no superseded claim is counted), and the unstarted-claim branch with its `CHECK`
assertion is not reached. Java never registered the dep (`SkyFunctionEnvironment.java:854`).

**The other direction** (a claim after the registration that did not signal the node): a
node is claimed again in one evaluation only after a commit and a rewind; a claim that ended
without a commit leaves an outcome, which keeps the in-flight state, and the entry answers
`ALREADY_EVALUATING`. That case never went through a freed state, so the move changes nothing
for it; the 57c reading stands.

**No new fault in the 38 lines.**
- Lock: `claims` is a field of the state under the node's mutex and is read and written only
  through the guard (`claim`, `claim_generation`, `claim_signals_pending`; the callers at
  `evaluator.rs:2652`, `:3872`, `:3939`, `:4853-4871` hold the lock). No new lock, no change of
  order.
- Wrap: `wrapping_add` on a `u32`, compared for equality only. Two generations collide only
  after 2^32 claims of one node between a registration and its take-back, each needing a
  rewind. Not reachable.
- `publish_outcome_of_claim` (`:595-609`): a claim whose generation is stale must have been
  counted as superseded. With the old field a stale claim could be hidden when the state was
  freed in between; with the new one it reaches the `check_state!`. That needs a publication
  by another thread while the owner still computes; the only such publishers are the cycle
  detectors (`simple_cycle_detector.rs:406`, `:436`, `short_circuiting_cycle_detector.rs:169`),
  which run after the threads ended, and the two of `evaluator.rs` (`:2630`, `:3766`) publish
  a claim their own thread holds. Not reachable.
- `publish_locked` now clears `committed_generation` in both branches (`:545`, `:553`).
  `publish_outcome_of_claim` cleared it already (`:615-617`); the other callers are those
  named above, none of which publishes while a claim of another thread is still signalling.

**The test.** `take_back_tells_a_new_claim_of_a_rewound_deferred_dep_from_the_one_that_signalled`
(`tests/deferring_lookup_test.rs:1800`) drives the schedule of R-1 on both routes: `p` waits
for `d`'s publication (`has_outcome`) before it rewinds, `p`'s second run claims `d`, `d`'s
second run holds until `n`'s first run is over, and `n` ends only after `d` is claimed again.
Without the repair the new claim is generation 1 again, the three conditions at
`evaluator.rs:3871-3875` are false, the dep's reverse dep is removed with no signal taken
back, and `n` commits with `signaledDeps=1` against no deps: the message the owner reports.
Its expectations (`n`'s own error; `n(D)`, `P(D)`, `d` run twice, `n` run twice) follow from
Java, where `n` never registered `d` and a rewound node runs again; none is taken from Blaze.

## 2. The S4

- **N-5 kind** (`evaluator.rs:2931-2942`): `take_undone_dep` first, then `interrupted_dep`,
  then aborted or in a cycle, and `saw_interrupt` is set for `Interrupted`, as
  `evaluate_node` does (`:2768-2772`). Done. Remark (S4): for `st.interrupted_dep` the return
  is `DoneEntry::awaiting_deps(Interrupted)`, where `resolve` returns
  `DoneEntry::undone(Interrupted)` (`:4039-4041`). I know of no effect; pick one on purpose.
- **NEW-2 note**: done.
- **`committed_generation` after a cycle detector's commit**: cleared at the publication
  (`in_memory_graph.rs:545`). Remark (S4): whether the in-flight state is then freed also
  depends on `claimed_not_started`, which `publish_locked` does not clear; I did not trace
  that (outside the diff, and no behaviour was claimed to depend on it).

## 3. New findings

- S1: none. S2: none. S3: none.
- S4: the two remarks of section 2.

**`blaze_util/src/concurrent`** (stage 0a: `error_classifier.rs`, `throwable.rs`, the module
note): nothing in `blaze_skyframe` at `7a016071` uses them (`git grep` for `concurrent::`,
`error_classifier`, `throwable`, `ErrorClassifier` finds one "skipped" comment at
`evaluator.rs:266`). Not reviewed, as asked.

## Not covered

- No test run and no probe by me; the owner's numbers are not verified.
- Not read again: what the earlier rounds found faithful (the take-back's other branches, the
  cycle detectors beyond their three publication sites, `eval_registered_dep`).
- The size claim in the field's note ("fits in the padding") is not checked.

## Verdict

**PASS**, bound to `7a016071`.

Open, not blocking: the residual of F-5 (S2, as before), two S4 remarks.
