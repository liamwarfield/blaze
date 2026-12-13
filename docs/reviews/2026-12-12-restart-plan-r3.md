# Restart plan, revision 3: re-check

Reviewer role: restart-plan reviewer (read-only). Date 2026-12-12.
Under review at `43ffe9b6`: `docs/skyframe-restart.md` (revision 3, sha256 `62f999b2…`, checked),
`scripts/restart-inventory`. Last review of this role: `2026-12-12-restart-plan-r2.md`, STOP at
`60ff9325`.

**Verdict: PASS, bound to `43ffe9b6`.** P1-1 is answered. Stage 0 may be cut and started with
its executor part. Two new P2 findings (N-1, N-2) are owed in the plan's text before stage 0's
mixed-mode engine work is cut; one (N-3) before stage 4. No P1.

## 1. Read and not read

Read: AGENTS.md; PORTING.md "Skyframe"; the plan's sections 1 to 8, 10 to 15 and the head of
appendix A; `scripts/restart-inventory` in full, and run (`check`, `sites`);
`engine-diff-57b.md` NEW-1; `evaluator.rs` at `084c8c44`, `register_deferred_deps` (:4699-4790)
only. Java at the pin: AbstractParallelEvaluator.java:440-530, :560-790, :950-1010;
SkyFunctionEnvironment.java:485-600, :845-870; NodeEntryVisitor.java:60-96, :160-172, :200-258;
ForkJoinQuiescingExecutor.java:70-87; AbstractQueueVisitor.java:138-212; NamedForkJoinPool.java:28-42;
QuiescingExecutorsImpl.java:125-170; Artifact.java:112-126; the `keepGoing(` sites;
BuildRequestOptions.java:66-82 and the readers of `useAsyncExecution`.

Not read: the plan's section 9, appendix B and most of appendix A; 5.5 and 5.6 beyond a skim;
STATUS.md beyond the head of the 22:10 paragraph; the r2 report beyond its finding list; the JDK's
`ForkJoinPool` (not in the tree); MultiExecutorQueueVisitor.java in full; the Rust take-back
(`evaluator.rs:3747-3862`), taken from the engine-diff review. I read revision 3's text, not the
diff line by line. Nothing was built or run except the inventory script.

## 2. Earlier findings

| Finding | State |
| --- | --- |
| P1-1 registration at the request | **Answered.** Section 2.2 is Java's order (see 4.1 below) |
| P2-1 mailbox | Answered (5.4; NodeEntryVisitor.java:69-94, :207-231; PartialReevaluationMailbox.java:84-91) |
| P2-2 executors | Answered; two text points, N-5 and N-6 |
| P2-3 tool, `ActionTemplateExpansionKey` | Answered for registrations and the row; the site finder has a hole: N-3 |
| P2-4 four files in the wrong stage | Answered (10.3) |
| P2-5 keep_going per key | Answered; the eleven sites cited are the eleven at the pin |
| P2-6 one driver, `PACKAGE` back-out | Answered for restartable mode (3.1, section 7); the reverse mix is N-1 |
| P3-1 to P3-14 | Spot-checked P3-2, -3, -4, -9, -10, -11, -12: answered. Not checked: P3-5 to -8, -13, -14 |
| P3-12 correction | **The plan is right, my r2 text was wrong.** `Artifact implements … ExecutionPhaseSkyKey` (Artifact.java:119-126), so an artifact key runs on the execution pool in shape (3); `BuildDriverKey implements SkyKey` only (BuildDriverKey.java:26), regular pool |
| P4-1 to P4-4 | Answered; P4-4 again stale, see N-2 |
| Section 9 risks | Named in section 13 |

## 3. New findings

**N-1 (P2, before stage 0's mixed-mode work). A blocking function that defers onto a restartable
dep is not specified.** Plan :447-460 (state 1) covers `eval_dep` and `eval_batch` only; :127
keeps B's registration "for blocking functions only". Between stage 2 and stage 3 (they run in
parallel, 4.2) a blocking deferring caller of 3.2 (`CONFIGURED_TARGET`, `ASPECT`, through
`transition_applier`) defers `BuildConfigurationKeyValueKey` and `PACKAGE`, which are then
restartable. Today `register_deferred_deps` answers `NeedsScheduling` with a thread claim
(`evaluator.rs:4737-4747`) and `eval_registered_deps` computes the claim inline. For a restartable
dep that contradicts state 1 ("no owning thread between runs") and the take-back's four states
(unstarted claim; in flight with an owner; `CHECK`; committed) have no case for a restartable dep
that is queued or between runs. Java has no counterpart (registration is after `compute`,
AbstractParallelEvaluator.java:696, :741-770). Text expected, in section 6 as a state of its own:
either (recommended) "a deferring lookup of a restartable dep by a blocking function does not
register at the request; it is the blocking request of state 1 (enqueue on the pool, one
`BatchCompletion` per pass), so no take-back exists for a restartable dep", or the claim, wait and
take-back rules for that dep kind, with tests in stage 0's matrix (throw without keep_going,
dep error, abort, with the dep queued, running, between runs, done).

**N-2 (P2, before stage 0's mixed-mode work). The plan keeps a take-back that has an open S1.**
Plan :3-5 cites the engine as passed; `engine-diff-57b.md` is STOP at the same `084c8c44` for
NEW-1 (`evaluator.rs:3834-3843`: a signal counted for a dep marked clean with an error, which
returns before signalling, AbstractParallelEvaluator.java:347-372). Plan :127, :681, :750 keep the
take-back "right until stage 7". Text expected: the header names the STOP; section 13 risk 7 says
stage 0 is cut on the engine with NEW-1 repaired; stage 0's mixed tests add the clean-marked
cached-error dep (without keep_going) under a blocking deferring parent and under a restartable
parent, with Java's result. Stage by stage see 4.1.

**N-3 (P2, before stage 4; cheap to fix now). `sites` misses requests made through
`blaze_repo_rules::SkyEnv`.** `crates/blaze_repo_rules/src/starlark/base_external_context.rs:1584`
(`self.base.env.get().values_missing()`, and :1580 hands the environment to a request) is not
found: the file has no `&mut Environment`, and the receiver is `.get()`, not `env`
(`ENV_RECEIVER`, script :53). The file is not in the plan, and it is the worker-environment file
of 5.6. Expected: the receiver rule takes `env.get()` / `env()` (or the files that name `SkyEnv`
count as whole files); appendix B gets the file (stage 4, Server 2).

**N-4 (P3). `check` accepts a name anywhere between backticks** (script :214), not in appendix
A's table: a function named only in prose passes without a stage. Expected: the name must be the
first cell of an appendix A row. It also cannot see a registration made through any wrapper other
than `.function(` / `.typed_function(`; I did not search for one.

**N-5 (P3). Plan :83-93, fork order.** Only `ForkJoinQuiescingExecutor` forks
(ForkJoinQuiescingExecutor.java:80-87). `MultiExecutorQueueVisitor` extends `AbstractQueueVisitor`
and calls `execute` on the pool, and analysis uses it whenever the CPU-heavy size is above 0
(QuiescingExecutorsImpl.java:134-141). Whether `execute` from a worker goes to that worker's own
queue is a JDK property. Expected: two probes, named apart: shape (1) (fork) and shape (2)/(3)
(`execute`), each at one thread; the pool takes its order per shape from the probe, not from the
fork rule.

**N-6 (P3). Plan :94-97, shape (4), to follow root's ruling.** The flag is read in four classes:
QuiescingExecutorsImpl.java:158, DynamicExecutionModule.java:81, IncludeScanningModule.java:327-375,
SkyframeActionExecutor.java:366-375. Expected: the ERROR (exit code 2) is raised where
`BuildRequestOptions` is processed, for every command that has it, not as `unported!` inside the
merged executor; otherwise three readers see `true` and take a path that is not ported.

**N-7 (P3). Plan 4.1, first row.** `concurrent.rs` holds no code, only 237 `PORT: skipped` lines;
`AbstractQueueVisitor`'s are :12-34 (23 lines), not :12-31, and the other six classes have 24 more
lines elsewhere in the file. New files under `concurrent/` need `mod` lines in `concurrent.rs`, and
its header (:1-10) states the blocking model and ruling 2 of 2026-11-19. Expected: the grant names
`concurrent.rs` too; a decisions entry supersedes ruling 2 for these classes.

**N-8 (P3). Plan 5.1, "throws".** Java invalidates the state at :480 before it decides to ignore
the throw (keep_going with values missing, :487), so the restarted function gets a fresh state.
Expected: say so in 5.1 (the entry, mailbox included, is removed on every thrown
`SkyFunctionException`, the ignored one too).

**N-9 (P3). Stage 0 as one piece.** See 4.5.

**N-10 (P4).** Plan :94-97 and 15.1 still ask for a ruling that root has given.

## 4. The six points

**4.1 P1-1.** Section 2.2 is Java's: a request reads and records
(SkyFunctionEnvironment.java:493-512, :519-530, :549, :583-591); after a null return
`addTemporaryDirectDepsTo` (:696), the empty-deps commit (:702-716), `addExternalDep` (:721-723),
`createIfAbsentBatchAsync` (:741-743), known children then `enqueueChild` (:752-770),
`registerExternalDeps` (:771-777), nothing after. "No take-back" is right:
`removeUndoneNewlyRequestedDeps` (:854-870) edits the environment's two collections only, and the
child-error path adds one edge (AbstractParallelEvaluator.java:640-650). Mixed graph: a restartable node over a blocking dep
(states 2, 3) is Java's ordinary path and sound, including a commit that races the registration.
A blocking node over a restartable dep is sound for plain requests (state 1) and unspecified for
deferred ones (N-1). Abort with both in flight: sound as written (state 5).
NEW-1's class, by stage: stages 0 and 1 keep it whole (every deferring caller is blocking; it
must be repaired in the blocking path, N-2). A restartable parent never has it: it registers
after the run, finds the clean-marked dep done and is signalled then, or is never signalled in an
aborting evaluation, as in Java. Stage 2 removes it for `PACKAGE`, the two glob keys and
`BuildConfigurationKeyValueKey`; stage 3 for the other four of 3.2. From then on the product
cannot reach it; it stays reachable in forced-blocking tests and on a back-out of stage 2 or 3
(section 7) until stage 7 deletes the code. The stage 2 to 3 window adds a member unless N-1 is
answered.

**4.2 P2-1, -2, -3, -5.** Answered. Pool per key matches NodeEntryVisitor.java:243-258 (CPU-heavy
first; execution only with a separate pool). All pools are `NamedForkJoinPool`, `asyncMode` false
(AbstractQueueVisitor.java:165-166, NamedForkJoinPool.java:34-40). The P3-12 correction is right.
Open: N-3, N-5.

**4.3 P2-4, P2-6, the 15.2 table.** None found unanswered among those checked (list in section 2).

**4.4 The tool.** Three files by hand (a loose pattern on every request method and
`values_missing`): `blaze_sky_exec/src/action_execution_function.rs` 17 of 17,
`blaze_sky_top/src/target_pattern_phase.rs` 23 of 23,
`blaze_sky_analysis/src/producers/dependency_map_producer.rs` 3 of 3. Over all crates the loose
pattern names 57 files the tool does not; of the eight I opened, seven are other types' methods
and one is a real miss (N-3). `check` on the working tree: 94 registrations, 90 files, 0
failures. It fails, as it should, for an unparsed registration, a name absent from the plan and
a site file absent from the plan; it does not fail for N-3 and N-4.

**4.5 Staging and estimate.** Stage 0 can land alone: no product function is marked, and the
restartable path is reached only by test functions. It is not neutral, though: every product
evaluation moves to the new pools (plan's own P4-3), so "every engine test passes in the old
mode" must be shown on the new pools, and a regression there cannot be told from one in the
restartable path. I recommend cutting it in two checkpoints: 0a, the `lib/concurrent` classes and
the pools under the blocking engine, with section 9's measurements; 0b, the restartable path and
the mixed mode. 0a needs neither N-1 nor N-2. No stage is off by a factor of two; the repair of
NEW-1 is outside the estimate and should be said to be.

**4.6 Root's decisions.** (1) `--experimental_async_execution` not ported, ERROR and exit 2: not
wrong against Java (default false, BuildRequestOptions.java:70-80), given a not-ported row; place
it as in N-6. (2) Executor classes in `blaze_util/src/concurrent/`: no duplication, the existing
file has no code of `AbstractQueueVisitor`, only the skip lines; the grant must cover
`concurrent.rs` itself (N-7). (3) `QuiescingExecutorsImpl` in blaze_runtime and the wiring in
blaze_sky_top: these are the Java packages (`lib/runtime`; SkyframeBuildView.java:694,
SkyframeExecutor.java:2330-2332). Right.

## 5. Owed

- Before stage 0's mixed-mode work (0b): N-1, N-2. Root can check the amended text against this
  report; this role re-checks only if the answer to N-1 is the second option (rules for a
  take-back on a restartable dep).
- Before stage 0 starts at all: N-6, N-7 (they decide where files and the error go).
- Before stage 4: N-3. Before the fork-join pool lands: N-5. Any time: N-4, N-8, N-9, N-10.
