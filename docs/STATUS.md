# Status

Updated 2026-12-04, 05:22 (root). **Running again on the user's word** (goal: complete the
port). Numbers cite their evidence; history is in `git log` and `docs/decisions.md`.

## Where things stand

- `main`: **checkpoint 56 (`2e043e0`**, code `5350d39`; builds from a clean snapshot worktree,
  pushed, binary `~/.cache/blaze/work/root-runs/blaze-2e043e0`, sha256 d7636a9d…, reuse-check
  ok on five scenarios; 198 `unported!(` and 143 `unimplemented!(` at the commit). It has the
  fixes of the two engine races that broke checkpoint 55 in server mode, but its review
  found a third crash of the same family (D-1: a throw without `-k` while a deferred
  dependency finishes elsewhere; 7 of 30 probe runs). Not a candidate for acceptance. Its
  server-mode suite run and the referee guard are scheduled (driver unit
  `root-suites-driver`, log `suites-driver-1204b.log`).
- Before it: checkpoint 55 (`8a38014`, code `e171f9d`; builds from a clean snapshot worktree,
  pushed, binary `~/.cache/blaze/work/root-runs/blaze-8a38014`, sha256 fbe92cfc…). Its reuse
  check FAILED on one of five scenarios (`failing-build`: 15 targets configured on the fourth
  command where the oracle has 14), and its server-mode suite run shows a crash regression
  (2,828 of 2,871 counted functions against 2,866 at checkpoint 54; an engine state check
  fails on configured targets of toolchain repositories). Both assigned; the referee guard
  on this binary was cancelled; checkpoint 56 waits for the fix.
- Before it: checkpoint 54 (`2a0c6b0`, builds from a clean snapshot worktree, pushed, binary
  `~/.cache/blaze/work/root-runs/blaze-2a0c6b0`, sha256 85829137…, reuse-check ok). Checkpoint
  53 is `5611029`, 52 `94787e8`, 51 `ebfc600` (both suite modes measured).
- The crash of checkpoints 49 and 50 in server mode (a second build in one server on Java
  targets) is explained and fixed in checkpoint 51: a release of the builtins' Starlark heaps
  while two cross-command memos still held their functions (docs/decisions.md, 2026-12-03).
  The reuse check has a scenario for it and runs at every checkpoint.
- At `2a0c6b0`: three reviews (the stall gate's deadlock fix with the removal of the remote
  fail-safe; a batch of re-checks: interpreter patches 0082 and 0086 to 0093, Google
  credentials, aspect integers, the execution graph log, the Starlark CPU profile, `print()`
  of an unfrozen `Args`; first reviews of dependency resolution on the state-machine driver
  and of Skyfocus) and suite runs in both modes (driver unit `root-suites-driver`).
- The server as the default mode waits for: the stall gate's re-check, the fail-safe's
  review, docs/server-default.md's blockers, then a daemon recording of the referee with
  zero failing items.
- **New oracle baseline**: `corpus/upstream-tests/oracle-9.3.2-v2.json`, 213 targets and 2,891
  functions (three runs under the committed harness, each passing `compare check
  --baseline`; `docs/upstream-tests.md`). Labels measured before 2026-12-02 stay with the
  first baseline (211 and 2,878) and are not compared with new ones. Next: the bridge
  (`8ecc520` once per mode under the new harness), then the newest checkpoint in both modes.
- Running (restarted 2026-12-03 after the usage limit): the implementer threads of the table under "Running" (assignments
  of 2026-12-02 in `docs/decisions.md`), and three Fable agents: the re-check of harness batch
  B rounds 2 and 3, the first review of Skymeld, the first review of the debugger and
  materializers (both reviews bound to `bdc0ea3`).
- After the harness commit: three oracle runs for `corpus/upstream-tests/oracle-9.3.2-v2.json`,
  then `8ecc520` once per mode as the bridge, then the newest checkpoint in both modes, all on a
  quiet machine (implementers pause while the unit `root-suite-5f68157` is active).
- Reviews owed after the first three: incremental builds round 3 (on the D7 table), rewinding
  round 4 (IS-2 test, IS-3), patches round 2 (0069), WebAssembly round 2, remote round 10 (on
  the round-10 response).
- Committed: referee batch 4 (PASS with conditions K1-K4; files and hashes in
  `docs/reviews/2026-11-27-audit-referee-4.md`; base
  `corpus/scores/blaze-ef66f55e904e.referee4.json`).
- The keeper runs as the user unit `blaze-keeper` (stops by itself after eight hours; restart
  it with the line under "To resume after a pause").

## To resume after a pause

**State on 2026-12-22, 17:31 (root).** The review of erratum 11 returned PASS at `43a0924c`
(sha256 of the erratum `22d7c808…bb3e0`; S1 0, S2 0, S3 5, S4 4; report
`docs/reviews/2026-12-22-restart-plan-r11.md`). Stage 0b may start. The plan it starts on is
now under `docs/`: revision 9 (`docs/skyframe-restart-r9.md`), erratum 10
(`docs/skyframe-restart-r10.md`) and erratum 11 (`docs/skyframe-restart-r11.md`), copied
unchanged from the engine owner's files; `docs/skyframe-restart.md` is revision 4 and is kept
as history. The review's findings P-1 to P-9 are owed at the steps it names, none before
0b's first landing. Disk: root deleted, with the user's word, the 27 old suite binaries, the
three November stores and 156 old probe outputs from the three owners' lists; 111 GB free at
17:28 with builds running.

**State on 2026-12-22, 17:27 (root).** The user answered three questions (deletions: go ahead;
`scripts/try-swap-test` in the sweep thread's session: go ahead; cross-crate grants: root's
call). The review of erratum 11 (restart plan) is running, bound to `43a0924c` and the file's
sha256 `22d7c808…bb3e0`; no stage 0b code before its verdict. The work list is the Java map at
checkpoint 57o (`~/.cache/blaze/work/root-runs/map-57o-needed.tsv`): the owners classify their
rows and land marker steps and the small ports approved in the decisions entries of 16:59 to
17:27. Open traces and ports: the third-build re-analysis in `trim_test_configuration_test`
(engine owner), the Starlark-semantics reads through the graph (Analysis 2 leads, two stages),
`ModuleActionContextRegistry` (exec-6), the interruptible action-dump shutdown (server-5).
The working tree had 351 `#[ignore]` at 17:12 and no `unported!(`. No guard and no suite has
run on 57o or on anything landed since; the next checkpoint (57p) and its guard and suite come
when the owners' queues are through.

**State on 2026-12-22, 16:52 (root).** Engine re-check 4 returned PASS at `3634468a` (the code
of checkpoint 57o, `b02f625e`); the STOP of 15:36 is lifted. Its four S4 findings: R-2 corrected
in `PORTING.md` by root; R-1, R-4 and the `lib.rs` half of R-2 are with the engine owner; R-3
goes into erratum 11. Next for the engine: the owner refreshes the erratum 11 draft (it is of
2026-12-13), then a new reviewer task reviews it, then stage 0b. In work at the owners: the
`BuildFailedException` message step (server-5 stages, Analysis 2 runs it, after trim and bsl);
the set split oracle record and port (config); exec-6's steps A, B, 6, C; the patch owner's ev1,
tp1, jsrc; the change-pruning question (engine owner). No guard and no suite has run on 57o.
Details: `docs/decisions.md`, entry of 16:52.

**State on 2026-12-22, 16:41 (root).** Checkpoint 57o is `b02f625e` (binary
`~/.cache/blaze/work/root-runs/blaze-b02f625`; check and build from a clean copy passed, no
tests run by it): 0 `unported!(`, 0 `unimplemented!(`, 393 `#[ignore]`. It holds the engine's
step 9, the repairs for the engine review's STOP; the re-check of A-1 to A-3 is a new reviewer
task bound to the commit after it. The review of the site removals outside the engine returned
PASS at `62fa38c2` (`docs/reviews/2026-12-22-site-removals.md`; F-2 with server-5, F-3 with
Analysis 2). After the re-check: the erratum 11 review, then stage 0b. Owners' queues: Analysis
2 adiag, wsf, apce, bsl, then the kept-graph finding of server-5 and F-3; server-5 trim (after
apce), F-11, F-2, the build-failure message for `rewinding_test.rs:1741`; exec-6 A, B, 6, C;
config h3b's assertion, whole-crate runs; patch owner ev1 (waits on Analysis 2's yes), tp1.
No guard or suite has run on 57o. Details in decisions 16:26 and 16:41.

**State on 2026-12-22, 16:17 (root).** Checks on 57n (`62fa38c2`) are complete: the guard's
FAIL is only the linked-binary differences (second reference `oracle-9.3.2-relink-1222`: eight
comparisons, each 100% MATCH), and the server-mode suite (`blaze-62fa38c-daemon`) retains 2,867
of 2,871 baseline functions, lost 4 (the X.509-v1 TLS functions, as on 57l), new 1. Cargo and
probes were released at 16:16. In hand: the engine owner's step 9 (repairs for the review's
A-1 to A-3; then a re-check as a new reviewer task, then `porting-159.md` into `PORTING.md`);
Analysis 2: adiag, wsf, apce, bsl; server-5: mieq, zips, the builtins file-node probe, trim;
config: h3, h3b, mi, pval; exec-6: A, B, 6, C (31 ConvenienceSymlinkTest cases); patch owner:
hs1 (heap stamp), evg2 (guard), ev1. Details in decisions 16:17.

**State on 2026-12-22, 15:36 (root).** The engine review of `62fa38c2` returned **STOP**
(`docs/reviews/2026-12-22-engine-steps.md`): A-1 (`depend_on_future` waits in error bubbling;
repair by code), A-2 (the `registerDependencies` row stood on a false premise; row corrected,
a row for bzl inlining added, ruled again in decisions 15:36), A-3 (ignore reasons: stage 5,
not 0b). The engine owner repairs them after the suite; then a new reviewer task re-checks,
then the erratum 11 review, then stage 0b. `skymeld_parallelism_test` at overlap 0 is failing,
not ignored. Guard on 57n: FAIL in both modes with the totals of 57l (145,412 of 145,505;
145,418 of 145,507), to be read with the second reference when the chain
(`root-runs/chain-57n.log`) ends; the server-mode suite (label `blaze-62fa38c-daemon`) runs
until about 16:12 and holds Cargo. Owners wait for root's word, with rulings of 15:35 in hand
(decisions 15:36).

**State on 2026-12-22, 15:12 (root).** Checkpoint 57n is `62fa38c2`, binary
`~/.cache/blaze/work/root-runs/blaze-62fa38c`. At it `crates/` holds 0 `unported!(`, 0
`unimplemented!(`, 0 `todo!(`; 430 `#[ignore]`. What the count does not see is listed in the
decisions entry of this time.

- Running: guard then server-mode suite on 57n (`root-runs/chain-57n.sh`, log
  `chain-57n.log`; suite label `blaze-62fa38c-daemon`); a Fable engine reviewer on `62fa38c2`
  (report `docs/reviews/2026-12-22-engine-steps.md`).
- Awake: engine (plans stage 0b; lands nothing of it before the erratum 11 review), Analysis 2
  (26 diff-reset tests, small fixtures), server-5 (the six places that use Bazel's fixed option
  list, a harness piece, a two-command probe), config (the aborted `pattern` event, three
  harness tests), exec-6 (ConvenienceSymlinkTest waits on server-5), patch owner (stale stubs,
  `Artifact.isFileType`, the flaky `heap_stamp.rs:179` panic). Resting: remote-9, query-6.
  Asleep: sweep, repo-tests-1.
- Known failing: `skymeld_parallelism_test` overlap 0 (stays failing; a session refused the
  ignore line and root did not add it). Flaky: `heap_stamp.rs:179` in `blaze_sky_top` starlark
  transition tests.
- Next reviewer tasks, one at a time: the other crates' landings of 12-22; erratum 11.
- For the user, new today: two sessions' permission checks refused steps (decisions, same
  entry); nothing was done around them.

**State on 2026-12-22, 14:32 (root).** Checkpoint 57m is `d46b4b24` (code `5cb2e046`), binary
`~/.cache/blaze/work/root-runs/blaze-d46b4b2`. Counts at it: `unported!(` 2, `unimplemented!(`
14, `#[ignore]` 482. In the tree at 14:32: 1, 10, 470. No guard or suite has run on 57m.

- The last site is `blaze_skyframe` `environment.rs` getState (engine step 5, staged); the 10
  `unimplemented!(` are stubs in `tests/not_ported.rs` (compute state 4, partial reevaluation 5,
  per-key keepGoing 1; engine steps 5 to 7).
- The parallelism regression (30 top-level targets, `--jobs=8`) waits for restart stage 5
  (one engine test) and stage 7 (two engine tests, with the thread cap), as corrected in the
  decisions entry of 15:36 and in the tests' own reasons; `skymeld_parallelism_test` at
  overlap 0 is failing, not ignored.
- Every owner now works its ignored tests, smallest first; tables are
  `~/.cache/blaze/work/<thread>/ignored-1222.tsv` (query's second one:
  `ignored-others-1222.tsv`). Config owes its landing times, whole-crate runs and table, and
  then takes the remote thread's finding 1 (no aborted `pattern` event in the BEP of a failed
  query; `~/.cache/blaze/work/remote-9/w22/findings-for-owners.md`).
- Awake: engine, Analysis 2, server-5, config, exec-6, query-6. Resting: remote-9. Asleep:
  patch owner (52 ignores in its crates, not yet tabled), sweep, repo-tests-1.
- When the counts are zero: guard and server-mode suite on that checkpoint, then one Fable
  review of the day's landings (new delegate task), then the engine's stage 0b.

**State on 2026-12-22, 13:20 (root).** The work is ordered by the user's decision of this day:
`unported!(` and `unimplemented!(` to zero first; exact output is not the bar. Counts at
checkpoint 57l (`21b28879`): 32 and 103. In the working tree at 13:18: 25 and 97.

- Checks on 57l: server-mode suite valid, 2,867 of 2,871 functions retained (the four lost are
  the X.509-v1 TLS functions). Guard: FAIL in both modes, on 23 linked binaries of brotli and
  re2 only; cause is the machine's glibc update of 12-18 (an oracle build of today, label
  `oracle-9.3.2-relink-1222`, matches Blaze 100% on `outputs` and `execlog`). Until the
  reference is re-recorded, read a guard run with that label as the second reference
  (decisions, 2026-12-22 13:20). The one-process suite on 57l was not run.
- Awake: engine (I3), Analysis 2, server-5, remote-9, config, exec-6, query-6; every plan per
  site is ruled (decisions, same entry). Asleep: patch owner, sweep, repo-tests-1. No reviewer.
- Next: landings come in with time and counts; rows go into `docs/not-ported.md` as steps land
  (I3's five are in; owed: I3 `registerDependencies`, server-5's three in
  `~/.cache/blaze/work/server-5/staged/not-ported-rows.md`, remote-9's NFC row); owners' whole
  crate runs; then checkpoint 57m. I3 sends thread-peak numbers before the parallelism repair
  R1 lands. query-6's printer steps need each owner's yes (exec-6's goes through root).
- Listed, not worked on: everything in the "deferred" list of the 12:10 entry, and the
  re-recording of the reference's build surfaces.

**2026-12-22 12:10.** **New priority from the user: every `unported!(` (32) and
`unimplemented!(` (103, all `blaze_skyframe` test stubs) goes first; exact output match is no
longer the golden standard (nothing is broken on purpose).** All threads stopped on the weekly
usage limit on 2026-12-13 at about 17:10 and nothing ran until today. **Checkpoint 57l is cut
and pushed: `ffc12710` with `21b28879`, binary `root-runs/blaze-21b2887`.** Its guard and the
server-mode suite run now (`root-runs/chain-1222.sh`, log `chain-1222.log`); no Cargo, no probe
until they end. Open: the parallelism regression at overlap 0 since 57k (engine owner); `s2b`
(analysis); whole-crate test runs of the config, analysis, server and query crates. Threads are
restarted at most four at a time, on their sites only: analysis (10), server (7), remote (4),
engine (4 and the 103 stubs), then config (2), execution (1), query (1 and `dump.rs`), and the
generated JSON site in `blaze_protos`. Reviews not started and deferred: plan erratum 11, skew
re-check 4, engine re-check 3. Details: `docs/decisions.md`, entry of 2026-12-22 12:10.

**2026-12-13 15:52.** **Server-mode suite on 57k: valid, 2,866 of 2,871 baseline functions
retained** (lost: the four X.509-v1 TLS functions and one GitHub read timeout in
`starlark_repository_test`, to be rerun). Guard on 57k PASS in both modes, equal to 57j.
Plan erratum 10 PASS (`1b63a20b`; N-34, N-35 owed); erratum 11 drafted. **The one-process
suite is not run on 57k; both suites run on 57l (cut not before 18:00, 20 minutes' notice to
the threads).** All ten threads got the end-of-suite word at 15:50:52 and are landing their
staged steps; the sweep thread runs the whole-tree JDK comparison (its second run after the
rewordings is what skew re-check 4 reads). Reviews to start later: erratum 11, skew
re-check 4, engine re-check 3. Details: `docs/decisions.md`, entry of 15:52.

**2026-12-13 15:07.** **Plan revision 9 PASSED** (0b's mixed-mode part released). On 57k:
engine re-check 2 STOP (only N2's order at one thread, which ends at stage 5a; N1 repaired),
JDK-skew re-check 3 STOP (N4b: about 46 more copied comment lines; owners rewording, a
whole-tree comparison follows the first suite). A hang with a malformed proxy URL is S1 with
the remote and server threads. Guard on 57k in one process equals 57j; the server-mode part
and the suite in server mode (unit started 15:05:00) are running: no Cargo, no probe until
root says so. Details: `docs/decisions.md`, entry of 15:07.

**2026-12-13 14:49.** **Checkpoint 57k is cut and pushed: `2c8eca08` with `af022309`,
binary `root-runs/blaze-af02230`, 38 `unported!(` lines.** Its guard is queued (unit
`root-guard-af02230`, started by `root-runs/guard-af02230-start.sh` once no probe server is
alive); the suite in both modes follows the guard. Running on `af022309`: engine re-check 2
and JDK-skew re-check 3; plan revision 8 is with the plan reviewer. The `FAILED: ` S1 of
14:24 is withdrawn (the oracle prints it too). Details: `docs/decisions.md`, entry of 14:49.

**2026-12-13 14:24.** **Plan revision 7: STOP on N-25** (a parked frame resumes one
task late at one thread); N-21 is answered and most of stage 0b's mixed-mode groundwork is
released on checkpoint 57k's commit. N1's repair is in the tree (13:57:48); 57k is cut on
the execution thread's report of its last two controls. The JDK comment rewrites are done
(27 flagged lines of 324 left, 2 of them JDK wording). Details: `docs/decisions.md`, entry
of 14:24.

**2026-12-13 14:11.** **/tmp ran out of inodes at 14:05 (leaked harness scratch); root
cleaned it with `scripts/reap-tmp-scratch` by 14:10.** Test runs between about 13:55 and
14:08 that failed with "No space left on device" do not count and are being rerun. The leak
(read-only directories under a TempDir) is with the execution thread. NTLM proxy
authentication and the engine's class A step landed. Checkpoint 57k still waits on the
execution thread's N1 repair. Details: `docs/decisions.md`, entry of 14:11.

**2026-12-13 13:57.** **Plan revision 6: STOP on N-21** (the requester's help loop
runs tasks not below its own node; a false cycle). Four STOPs stand: engine re-check, skew
re-check, plan r5 (answered), plan r6. Parts of stage 0b that do not touch the mixed mode
are released on a commit holding the routing fix; revision 7 is with the engine owner.
`unported!(` lines: 42. Details: `docs/decisions.md`, entry of 13:57.

**2026-12-13 13:50.** **The routing fix is in the tree and probed: the race at one
execution thread is gone, the order is still not Bazel's** (oracle g1..g4 failing at g2;
Blaze g4..g1 failing at g4, 10 of 10), so N2 stays open until plan stage 5a. Plan revision 6
is with its reviewer since 13:45. `unported!(` lines: 43. Row 6 is judged by the oracle.
Timing and the 50 repeat rounds of the routing fix are not judged yet. **Checkpoint 57k
waits on** the execution thread's N1 repair and jdk-comments-1's rewrites. Disk 128 GB free
after a clean at 13:47. Details: `docs/decisions.md`, entry of 13:50.

**2026-12-13 13:05.** **Three STOPs stand: the engine re-check and the skew re-check on
57j, and the restart plan's revision 5** (N-11: the mixed mode's order at one thread; N-13:
the inventory check). The skew findings are repaired in the tree; the engine's N1 is with
the execution thread; N2 is confirmed by probe (at `--jobs=1` Blaze reports another action's
failure than Bazel) and the routing fix that lands now does not close it: Bazel's order
comes from restarts, so it closes with a restartable ACTION_EXECUTION, which the engine
owner proposes as an early stage in plan revision 6. **Next: checkpoint 57k** (N1, the
routing fix, the comment rows), guard, suite in both modes, three re-checks. Details:
`docs/decisions.md`, entry of 13:05.

**2026-12-13 12:59.** **Checkpoint 57j (`f16ce89e`): guard equal to 57i in both modes
(145,498 of 145,505; 145,504 of 145,507); the engine re-check and the JDK-skew re-check 2
both STOP; no suite ran on it.** Blocking, all routed: N1 (the action meter's permit held
across a wait; execution thread), N2 (order of actions at one execution thread; engine
thread lands fix4, which reverses root's ruling of 12:42), N4 (JDK comment text copied into
three files; server and configuration threads), with N5 (S2) and the red
`whole_dict_readers_test`. **Next: checkpoint 57k when those are in, then guard, the suite
in both modes, and re-checks by both reviewer roles.** Running: the restart-plan reviewer
on plan revision 5 (stage 0b does not start before its PASS and fix4's re-check). The
working list of unported sites is `~/.cache/blaze/work/sweep-2/reports/unported-all.tsv`
(53 `unported!(` lines, 18 of them reachable by valid input). The sweep thread still
cannot swap (waiting on the user); repo-tests-1 goes on with single steps. Details:
`docs/decisions.md`, entry of 12:59.

**2026-12-13 12:42.** **Checkpoint 57j is `e9959782` with `f16ce89e`** (binary
`root-runs/blaze-f16ce89`; 51 `unported!(`, 111 `unimplemented!(`, 721 `#[ignore` at the
commit). It answers the engine review's F1 and F2 (action meter; batch order) and the skew
review's N1 to N3 in code; the owner measured 8 running actions at `--jobs=8`. **Known red
at 57j: `blaze_sky_top` `whole_dict_readers_test`** (with the config thread). Running on the
commit: the guard (`root-guard-f16ce89`, output `root-runs/guard-f16ce89.out`), the engine
re-check and the JDK-skew re-check 2. Next: the suite in both modes (not yet started), a
plan reviewer for the engine owner's plan revision 5. Waiting on the user: the sweep
thread's refused swap (below) besides the older items. Details: `docs/decisions.md`, entry
of 12:42.

**2026-12-13 11:53.** **No checkpoint since 57i (`b6d5c8b2`); HEAD is `31ab49aa` (records
only).** In the tree, not committed: the action meter (engine finding F1, landed 11:39:19),
the URI port (skew N1 to N3), the execution thread's S1, and every owner's landing since
10:54:21. Open before checkpoint 57j: the engine thread's batch-order step F with its
measurements (peak of running actions at `--jobs=8` must read 8); the execution thread's
repair of the harness tests (red in the tree until then). Waiting on root's word: the server
thread's computed-default step (after the patch owner's profiler re-key), then its crash
row. Then: checkpoint 57j, guard, the suite in both modes, re-checks by the engine and skew
reviewer roles. Details: `docs/decisions.md`, entry of 11:53.

**2026-12-13 11:21.** **Checkpoint 57i (`b6d5c8b2`): guard equal to 57h in both modes
(145,498 of 145,505 and 145,504 of 145,507); engine review STOP, skew re-check STOP,
ignored-tests re-check PASS.** Open before the next checkpoint: the engine thread ports
`ActionConcurrencyMeter` (the missing bound on running actions; 12 to 13 at once under
`--jobs=8`) and answers the batch-order finding F2 with its probe; the execution thread
lands its S1 for seven targets and then repairs the tests the harness change turned red
(they are red in the tree until then). The skew findings N1 to N3 are answered in the tree
(one `java.net.URI` port). Then: checkpoint 57j, guard, the suite in both modes, re-checks
by the same reviewer roles (engine, skew). Details: `docs/decisions.md`, entry of 11:21.

**2026-12-13 11:06.** **Checkpoint 57i is `38dcd5e6` with `b6d5c8b2`** (binary
`root-runs/blaze-b6d5c8b`, sha256 `f4d3845a…`; tree copied under the tree lock at 10:54:21;
59 lines with `unported!(`, 112 with `unimplemented!(`, 771 with `#[ignore` at the commit by
`git grep -c`). It holds engine stage 0a whole (the parallel evaluator on a fork-join pool).
**Open S1 at this commit, found 11:00: it runs 12 to 13 actions at once under `--jobs=8`**
(57h: exactly 8); the engine thread's fix4. Running on the commit: the referee guard (unit
`root-guard-b6d5c8b`, output `root-runs/guard-b6d5c8b.out`) and three Fable reviews (engine
stage 0a; JDK-skew re-check 1; ignored-tests audit re-check 1), reports to
`docs/reviews/2026-12-13-{engine-diff-57i,jdk-version-skew-recheck1,ignored-tests-audit-recheck1}.md`.
The suite in both modes waits for fix4. Every test run of every thread goes with
`BLAZE_NO_NETWORK=1`; tests through the build-test harness are held until the execution
thread's repair (built-in modules as local-path overrides) is in. Checkpoints are cut with
`~/.cache/blaze/work/root-runs/checkpoint3.sh`; steps go through `scripts/try-swap-test`
under the tree lock. Details: `docs/decisions.md`, entry of 11:06.

**2026-12-13 06:30.** **No checkpoint since 57h; the engine wiring is half in.** Steps 1 to 3
of the engine series are in the tree (05:58, 06:17, 06:22); step 4 is out again after two
tries and goes after two S1 repairs (the BUILD-thread `analysis_test` fault, the completion
dependency order). No checkpoint is cut before step 4 and the owner's measurements; then the
guard, the suite in both modes and a new engine review. The audit of ignored tests is a STOP
at `f9ba85c4` (`docs/reviews/2026-12-13-ignored-tests-audit.md`): 917 ignored tests, 185 of
them with a stale reason, 106 waiting on the evaluator's restart model, 83 on the protobuf
test protos; three blocking findings are with their owners. In the tree at 06:17: 70
`unported!(` (87 at 57h). New S1s found since 05:56: a deadlock in the lease extension's
scheduler (remote thread), a computed default made in a BUILD thread (server thread).
Details: `docs/decisions.md`, entry of 06:30.

**2026-12-13 05:56.** **Checkpoint 57h is `75845a51` with `040f6142`** (binary
`root-runs/blaze-040f614`; tree copied 05:15:36; 87 `unported!(`, 112 `unimplemented!(` at the
commit). Guard: one process 145,498 matching, 58 allowed, of 145,505; server mode 145,504, 56
allowed, of 145,507; 0 regressed in both. No suite on 57h. The depset conversion review (N-9,
N-10): PASS at `040f6142`. Details and the list of what is and is not in 57h:
`docs/decisions.md`, entry of 05:56.
- **Engine wiring**: the engine owner has the word for step 1's real swap. From that swap
  until its step 4 and measurements: no checkpoint. Then guard, suite in both modes, a new
  engine review (Fable).
- **Open S1 findings in the tree** (owners in the decisions entry): the BUILD-thread
  `analysis_test` cells, the target-completion deps, the overlay links at `beforeCommand`, the
  option value's Java class, one failing `blaze_client` test, a hanging
  `remote_lease_extension_test` to confirm.
- **`unported!` work in progress**: config thread (six sites in `blaze_build_config`,
  `blaze_sky_loading`, `blaze_rules`, then three in the `blaze_sky_top` harness), patch owner
  (lists for six in `blaze_packages` and ten in `blaze_analysis`), server thread
  (`mod_command.rs:577`), query thread (the builtin stub lists).

**2026-12-13 04:45.** **57g (`a2f0ed0b`) is measured and reviewed** (details: `docs/decisions.md`,
entry of 04:45). Guard: one process 145,498 matching, 58 allowed, of 145,505; server mode
145,504, 56 allowed, of 145,507; 39 rows, 7 gained, 0 regressed against `referee4` in both.
Suite, server mode only (`blaze-a2f0ed0-daemon`): 2,867 of 2,871 functions, 210 of 212
targets, C2/C3/NA ok (the four lost are the TLS and mTLS cache functions, as on 57b and 57f).
The one-process suite was not run on 57g. Memory after workerd's analysis: 1,326.5 MiB on 57f,
1,340.4 MiB on 57g. Rest re-check 5 and depset re-check 5: PASS at `a2f0ed0b`.
- **Open findings from the depset review** (S1 by reading, older code, not blocking): N-9 and
  N-10, with the analysis thread; a repair gets a new review task.
- **Order now**: the patch owner's exit-code swap (56 sites, six crates), then the threads'
  queued swaps (sweep: network metrics, log lines, uploader count, JSON sites, rc-file logs,
  shell escaping, type-checker sites, the required `FileSystem` method; config:
  `cpp_compile_action.rs` message; exec-6: equality and io messages; server: `bw`, then the
  rule-set objects at root's word). Then **checkpoint 57h, before the engine owner's first
  real swap**, with the guard. The engine owner may hold in-tree sessions (marker
  `~/.cache/blaze/work/i3/stage0a/IN-TREE`) but swaps step 1 only at root's word after 57h's
  copy; from then until its step 4 and measurements, no checkpoint; then guard, suite in both
  modes, a new engine review.
- **Probes waiting for a quiet machine** (none while a guard or suite unit is active): the
  config thread's Skyfocus probes, exec-6's `tr.sh` (the `touch` step), the server thread's
  preemption probe against the oracle with `--batch`, the sweep's JDK and Gson probes and
  `--client_debug`, the analysis thread's N-9 and N-10 lines.
- Tree counts at 04:10: 85 `unported!(`, 112 `unimplemented!(` (103 in `blaze_skyframe`).

**2026-12-13 03:55.** **Checkpoint 57g is `bc77fdbf` with `a2f0ed0b`** (binary
`root-runs/blaze-a2f0ed0`, sha256 43f61b96…; check clean at the first attempt, reuse-check ok,
pushed; 86 `unported!(`, 113 `unimplemented!(`). It carries the depset identity repair in form
(i'), environment N-7, `get_primary_output` as `Option`, the `valueLookupLock` move and the
rest listed in `docs/decisions.md` (entry of 03:41).
- **Running on 57g** (driver `root-runs/suites-driver-1213b.sh`, log `suites-driver-1213b.log`):
  the workerd memory measurement against 57f (`root-runs/analysis-rss-57g.out`), the guard
  (`guard-a2f0ed0`, `guardd-a2f0ed0`), then the suite in server mode only
  (`blaze-a2f0ed0-daemon`). Watch the logs for "Re-entrant evaluation for request".
- **Reviews running** (Fable, new tasks): depset re-check 5 and rest re-check 5 (N-7), both
  bound to `a2f0ed0b`; reports `docs/reviews/2026-12-13-performance-{commits,rest}-recheck5.md`.
- **No checkpoint** from the engine owner's first wiring step until its steps 1 to 4 and
  measurements are in (`root-runs/briefs/after-suite-1213a.md`, section "Added 03:20"); the
  checkpoint script waits while `~/.cache/blaze/work/i3/stage0a/IN-TREE` exists.
- **Cross-crate swaps, one at a time**: done: `get_primary_output`, the `RuleClassUtils` move.
  Next: exec-6's `OutputGroupSet` (has the word), then its `BinTools` field, the exit-code
  swap, the rule-set objects (server), the engine series.

**2026-12-13 01:10.** **Checkpoint 57f is `5307bac8` with `2a0b980d`** (binary
`root-runs/blaze-2a0b980`, sha256 61221ddc…; workspace check clean from a clean snapshot at the
first attempt, reuse-check ok, pushed; 84 `unported!(` and 124 `unimplemented!(` at the commit).
It adds to 57e: the environment repair (the configuration value makes and holds its action
environment; series D and E with the oracle's keys), `mkfifo` and `UnixFileSystemTest`, the
native transition hooks (`ConfigurationTransition::Native`, the factory payload, the trimming
override), `fromConstantForTesting`, the warm build's `starlark_semantics` read, the shared
`process_execution_errors` in `build.rs`, `Facts::at` as an evaluation error, the silent
file-system defaults closed in `blaze_exec` and `blaze_remote`, the every-evaluator scan
repaired.
- **Measured on 57f (`2a0b980d`), 02:58.** Guard, both modes, against `referee4`: 39 rows, 7
  gained, 0 regressed (one process 145,498 matching, 58 allowed, of 145,505; server mode
  145,504, 56 allowed, of 145,507); equal to 57c's. Suite: one process (`blaze-2a0b980`)
  2,748 of 2,871 functions and 175 of 212 targets, nothing lost against 57b; server mode
  (`blaze-2a0b980-daemon`) 2,861 and 208 in the full run, which does not meet C3 (one
  compiler killed for memory); the two targets it lost to its environment
  (`bazel_proto_library_test`, `remote_downloader_test`) pass alone
  (`blaze-2a0b980-daemon-r2`), which gives 57b's 2,867 and 210. Details in
  `docs/decisions.md`, entry of 02:59.
- **Next, one cross-crate swap at a time** (list: `root-runs/briefs/after-suite-1213a.md`):
  the env N-7 oracle probe (patch owner), `get_primary_output` to `Option`, the output-group
  set type (exec-6), the exit-code swap, the rule-set objects (server). Depset identity in
  form (i') is being written by the analysis thread; the checkpoint that carries it gets the
  fifth depset re-check and root's workerd memory measurement.
- **Reviews**: depset re-check 4 at 57e (`f4e0f01b`): **STOP**, N-6 (a converted depset can
  take another depset's set object; oracle probe), with N-7 (empty `OutputGroupInfo`) and
  N-8; the analysis thread first compares a fifth patch with Java's own form (the set built
  when the depset is made) and root decides. Rest re-check 4 at 57f (the environment
  repair): running. Engine-diff at 57d: PASS.
- **Agreed and waiting**: the syscall-cache swap in the analysis harness (staged); the kept
  executor with `invalidateFilesUnderPathForTesting` (12 `AnalysisCachingTest` tests); the
  option-diff predicate in four steps (rso first; 26 tests); the engine's edge-free read for
  `lookupInput`; `NetUtil` once in `blaze_util`; `PackageOverheadEstimator`; the 0098
  amendment for a function's type.
- **Next**: the suite and guard results; the depset decision and repair; then the two
  cross-crate swaps (exit codes, then rule-set objects), one after the other.

**2026-12-13 00:50.** **Checkpoint 57e is `6d8ddbc6` with `f4e0f01b`** (binary
`root-runs/blaze-f4e0f01`, sha256 e0a36fc3…; workspace check clean from a clean snapshot at the
first attempt, reuse-check ok, pushed; 86 `unported!(` and 124 `unimplemented!(` at the commit,
84 and 124 at 57d: the two more are the read-write channel default and stage 0a's pool
factories). It holds the depset identity repair (N-4, N-5 of the depset review), the
`FileNotFoundException` sites in `blaze_exec` and `blaze_shell`, read-write byte channels,
`getIoFile`/`getNioPath`, `getxattr`, `SkyframePackageManager` getBuildFile/isPackage,
`AnalysisCachingTest` (15 run, 38 ignored), the `SyntheticAttributeHashCalculator` tests,
`AbstractQueueVisitor` (stage 0a step 2), patches 0098 and 0099.
- **Reviews at 57d (`7a016071`)**: engine-diff PASS (R-1 repaired); rest re-check 3 PASS with
  a new S1 open and older than 57d (the configuration's action environment is interned late;
  oracle key `d55e1983…`, Blaze `986d95ad…`): the repair is designed (the configuration value
  holds the action-layer instance), the config side is with the config thread and the rest
  with the patch owner. Reports `docs/reviews/2026-12-13-*.md`.
- **Re-check bound to `f4e0f01b`, running**: the depset role (fourth re-check).
- **No suite and no guard on 57d or 57e.** Both run on the checkpoint that carries the
  environment repair too, with the workerd build and `scripts/workerd/aquery-compare`.
- **Known failing**: `blaze_starlark` `every_evaluator_test` (a source scan) since 57c, on a
  test file in `blaze_packages`; with the query thread.
- **Routed, silent defaults until done**: `RemoteActionFileSystem`, `RemoteInMemoryFileSystem`
  (exec-6), `RemoteExternalOverlayFileSystem` getxattr and `RemoteExternalFileSystem` (remote),
  `BundledFileSystem` (config) inherit trait defaults for methods their Java classes override.
- **Next**: the environment repair and its checkpoint, the re-checks, the suite and guard;
  then the two cross-crate swaps (exit codes, rule-set objects), one after the other.

**2026-12-13 00:30.** **Checkpoint 57d is `7a016071`** (binary `root-runs/blaze-7a01607`,
sha256 e1f99c45…; workspace check clean from a clean snapshot at the first attempt, reuse-check
ok, pushed; 84 `unported!(` and 124 `unimplemented!(` at the commit, 98 and 124 at 57c). It
holds what the environment-order STOP asked for (the collector called at Java's seven explicit
points, both strong environment caches emptied at a collection, the oracle-keyed series C and
R), the engine's R-1 and three S4, the javacopts path-mapping repair, `FileNotFoundException`
at stream opens (lock file, credentials, disk cache), the file-system suites, and the sites and
tests ported since 57c.
- **Not in 57d**: the depset identity repair (N-4, N-5; the analysis thread is writing it; it
  is in the tree in part); the sweep thread's `createReadWriteByteChannel` and
  `getIoFile`/`getNioPath` (landed after the snapshot).
- **Re-checks bound to `7a016071`, running**: the rest role (third re-check, the collector's
  call sites) and the engine-diff role (R-1). The depset role waits for the checkpoint that
  carries its repair.
- **No suite and no guard on 57d yet.** Both are run on the checkpoint that carries all three
  repairs, with the workerd build and `scripts/workerd/aquery-compare`. The last suite is
  57b's and the last guard 57c's (below).
- **Next**: the depset repair, then a checkpoint with it and its re-check; the suite and the
  guard there; the two cross-crate swaps (exit codes, rule-set objects), one after the other.

**2026-12-12 23:47.** **Checkpoint 57c is `b69fadde` with `b8fa4226`** (binary
`root-runs/blaze-b8fa422`, sha256 b0204157…; workspace check clean from a clean snapshot at the
first attempt, reuse-check ok, pushed; 98 `unported!(` and 124 `unimplemented!(` at the commit,
129 and 124 at 57b). It holds the repairs of the findings of the reviews of 57b: depset
identity in a kept graph (N-1b), environment order across commands (N-1; `blaze_util::system_gc`),
the engine's take-back (NEW-1) with OPEN-1, N-5, O-2 and the five S4, R-3, R-5; Java's
`Double.toString` digits (patch 0008 amended), patch 0097; the sites and tests ported since 57b.
- **Not in 57c**: no `system_gc()` call site outside tests (the two in `skyfocus.rs` landed
  after the snapshot; `incremental.rs` and the server thread's four are being written); the
  javacopts path-mapping repair (S1, open); the sweep thread's file-system suites; a stray
  `unix_file_system.rs.swaptest.SU5DAI` of the swap tool is in the commit and is removed by
  the next commit (`*.swaptest.*` is now ignored).
- **Suite on 57c: not run yet.** The last suite is on 57b (`084c8c44`): server mode 2,867 of
  2,871 counted functions and 210 of 212 counted targets (the 4 lost are ruling D16's);
  one process 2,748 of 2,871 and 175 of 212 (nothing lost against checkpoint 54). Baseline
  `corpus/upstream-tests/oracle-9.3.2-v2.json`.
- **Guard on 57b, one process** (label `guard-084c8c4`): brotli 998 of 1,001 compared (3
  allowed, 3 failed), re2 12,854 of 12,857 (55 allowed, 3 failed, 1 extra); the accepted base
  `blaze-ef66f55e904e.referee4` has 997 of 1,002 and 12,853 of 12,858. workerd: all nine
  commands gave the oracle's exit codes and the build passed (exit 0, 2,995.6 s, 6,380
  spawns), but the recorder was killed at its 14 GB cap while normalising Blaze's 7.7 GB
  execution log, so workerd has no score at 57b, and the server-mode half did not run. The
  oracle recording of workerd has no build step; the guard on 57c records workerd with the
  oracle's steps only (mod, query, cquery, aquery).
- **Guard on 57c** (labels `guard-b8fa422`, `guardd-b8fa422`; 23:47 to 00:03): one process
  brotli 998 of 1,001, re2 12,854 of 12,857, workerd 131,646 of 131,647 compared; server
  mode brotli 1,001 of 1,002, re2 12,857 of 12,858, workerd the same. Against the base
  `referee4`: 39 rows, 7 gained, 0 regressed in both modes. workerd's query and cquery
  surfaces match in full; its aquery under the protocol exits 8 on a fresh output base on
  both sides (the oracle too; the reference holds a post-build output put in by hand), so
  13,425 action items count as failed for every candidate. The action surface is measured
  by `scripts/workerd/aquery-compare` on a built output base: owed for the next checkpoint,
  with the workerd build.
- **Reviews at `b8fa4226`**: engine-diff re-check PASS (R-1, S2, open with the engine
  owner); rest re-check 2 STOP (the collector's call sites: six of seven are in the tree
  since, site 6 and N-3 and the oracle-keyed tests are being landed); depset re-check 3
  STOP (N-4 by reading, to be decided by an oracle run; N-5). Reports under
  `docs/reviews/2026-12-12-*-57c.md`, `…-rest-recheck2.md`, `…-commits-recheck3.md`.
- **Next**: the repairs for the two STOPs and a checkpoint 57d for their re-checks; the two cross-crate swaps (exit codes, rule-set objects),
  one after the other; the suite on 57c (Cargo held for its length); stage 0a of the restart
  plan (the engine owner).
- Two tracked scripts under the protected `scripts/w4/` (`compare-config`,
  `oracle-platforms`) are deleted in the working tree since 2026-12-06; every checkpoint
  leaves them at HEAD. Not decided.

**Resumed 2026-12-12 16:50.** While the port was paused, another agent of the user's made four
performance commits on `main` (`d52c52e1`, `43a077f9`, `baab60e9`, `c44eaf05`) and five document
commits (README, `LICENSE`, `NOTICE`); `main` is `aad6e198`. They are merged into the working
tree with the uncommitted work of the pause; the merged tree compiles. Not yet measured by the
suite or the guard, not yet reviewed: a binary of `aad6e198` is being built for both, and two
reviews bound to `aad6e198` are running (`docs/reviews/2026-12-12-performance-engine.md`,
`docs/reviews/2026-12-12-performance-commits.md`). One S1 found so far by the analysis thread
(the lazy `ctx.files` struct in `==` and `+`), being repaired. The engine diff frozen on 12-04
is void; the engine owner answers the paused reviews' provisional findings before a new
freeze. All nine implementers run again (brief: `~/.cache/blaze/work/root-runs/briefs/neon-1212.md`).
The record below is the state at the pause, kept for the order of what was waiting.

**Paused 2026-12-04 07:45 (the user's weekly quota is exhausted). State at the pause:**
- `main` holds documents only since checkpoint 56 (`2e043e0`). The working tree (439 changed
  paths, unreviewed, may not compile) is saved as a snapshot commit `178c4314` under the local
  ref `refs/snapshots/pause-1204` (`git show 178c4314:<path>`); it is not pushed and is not a
  checkpoint.
- All nine implementers and both reviewers were told to stop with no file half-edited and
  their position in `~/.cache/blaze/work/<dir>/STATE.md`. The two reviews (engine diff before
  checkpoint 57, report `docs/reviews/2026-12-04-engine-diff-57.md`; the restart plan, report
  `docs/reviews/2026-12-04-restart-plan.md`) were asked to leave a partial report without a
  verdict; they are restarted as new tasks from those files.
- Waiting when the pause came, in this order: the query thread's seam patch
  (`~/.cache/blaze/work/query-6/seams/seams.patch`) is in (its report after the pause: applied,
  six crates checked clean at 07:31; seven new query tests not compiled yet), so the first
  thing on resume is root's "clean" line to the configuration thread; then the
  configuration thread's scoped step (scope 1, route R, the fragment cache line); the server
  thread's `extra_keywords` step; the patch owner's fix of the parameter type checks
  (`glob(range(3))`, `proto.encode_text(struct)`) and of
  `blaze_exec/tests/file_artifact_value_test.rs:265`; the engine owner's binary of the
  frozen state (`~/.cache/blaze/work/i3/bin/blaze57r`) with its probe runs; the sweep
  thread's aquery measurement of workerd.
- Checkpoint 57 needs: the engine review's PASS, the tree compiling, the type-check
  regression fixed, then the snapshot, the suite, and the guard with workerd in both modes.
- Root's watcher (`root-tree-watch`) was stopped; restart it on resume:
  `systemd-run --user --collect --unit=root-tree-watch --slice=app-t3code-agents-jobs.slice -p RuntimeMaxSec=86400 bash ~/.cache/blaze/work/root-runs/tree-watch.sh`.

1. `scripts/cpu-cap apply` (CPU and memory limits are runtime settings), then the keeper:
   `systemd-run --user --collect --unit=blaze-keeper --slice=app-t3code-agents-jobs.slice -p RuntimeMaxSec=28800 -p MemoryMax=1G bash ~/.cache/blaze/work/root-runs/keeper.sh`
   (`scripts/reap-idle-servers` every three minutes, `scripts/clean-target` below 90 GB).
2. Each implementer continues in its own thread with a message ("continue from your
   STATE.md"; the notes are `~/.cache/blaze/work/<dir>/STATE.md`); the threads are listed under
   "Running".
3. A checkpoint: `~/.cache/blaze/work/root-runs/checkpoint2.sh "<subject>"` (snapshot of the
   tree into a worktree, protected paths put back to HEAD there, check and build of that
   commit, `main` moved and pushed only when the check passes, then
   `scripts/incremental/reuse-check`). Do not commit on `main` while it runs. Then the reviews
   owed.

## State

- **Checkpoint 46 is `8ecc520`**; it builds from a clean checkout (binary
  `~/.cache/blaze/work/root-runs/blaze-8ecc520`). Checkpoint 45 (`e205a17`) does not build and
  was pushed by root's error; 46 repairs it.
- **Accepted baseline is still `ef66f55`.** Nothing after it has been through acceptance.
- **Outer measure** (Bazel's own integration suite; the oracle passes 211 targets and 2,878
  functions; `docs/upstream-tests.md`):

  | Code | Label | Targets | Functions |
  | --- | --- | ---: | ---: |
  | tag v0.1.0 | `blaze-v0.1.0-r3` | 63 | 1,401 |
  | `e8b79c0` | `blaze-e8b79c0` | 120 | 2,220 |
  | `5f68157` | `blaze-5f68157` | 140 | 2,411 |
  | `374c631` | `blaze-374c631` | 159 | 2,619 |
  | `a673e29` | `blaze-a673e29` | 163 | 2,679 |
  | `38cd662`, server mode (opt-in) | `blaze-38cd662-daemon` | 190 | 2,803 |
  | `b216603` | `blaze-b216603` | 168 | 2,729 |
  | `b216603`, server mode (opt-in) | `blaze-b216603-daemon` | 190 | 2,774 |
  | `8ecc520` | `blaze-8ecc520` | 169 | 2,715 (9 lost against `b216603`: one `unported!` of the Skymeld port; assigned) |
  | `8ecc520`, server mode (opt-in) | `blaze-8ecc520-daemon` | 190 | 2,779 (disturbed run: 7 targets timed out while another heavy job ran beside it; not reproduced; to be measured again) |

  New baseline (`oracle-9.3.2-v2.json`: 213 targets, 2,891 functions; harness `e7273db`; not one
  series with the table above):

  | Code | Label | Targets | Functions |
  | --- | --- | ---: | ---: |
  | `8ecc520` (bridge) | `blaze-8ecc520-iso` | 170 | 2,727 |
  | `8ecc520`, server mode (bridge) | `blaze-8ecc520-iso-daemon` | 199 | 2,837 |
  | `9266a37` (checkpoint 50), server mode | `blaze-9266a37-daemon` | 195 | 2,794 (not a figure: `compare check` not met, one OOM kill; a crash regression in Java builds of a reused server, 62 functions lost against the bridge; being fixed) |
  | `ebfc600` (checkpoint 51) | `blaze-ebfc600` | 171 | 2,744 (111 of the 147 not retained pass in server mode) |
  | `ebfc600` (checkpoint 51), server mode | `blaze-ebfc600-daemon` | 200 | 2,855 (36 lost: 9 porting defects assigned, 4 the declared gap of ruling D16 (X.509 v1 test certificates), 23 that inspect or drive the JVM) |
  | `2a0c6b0` (checkpoint 54), server mode | `blaze-2a0c6b0-daemon` | 204 | 2,866 (25 lost: 4 the declared gap of ruling D16, 21 that inspect or drive the JVM, one of them (`test_sigquit`) ported and failing in the full run, assigned; this checkpoint has the review finding R5-1, builds of 30 or more top-level targets not parallel; 11 gained and 0 lost against checkpoint 51) |
  | `2a0c6b0` (checkpoint 54) | `blaze-2a0c6b0` | 173 | 2,748 (4 gained and 0 lost against checkpoint 51) |

  | `8a38014` (checkpoint 55), server mode, harness of batch C | `blaze-8a38014-daemon` | 193 of 212 counted | **2,828 of 2,871 counted: a regression** (a crash from the engine's new deferring lookup on configured targets of toolchain repositories, 19 logs; 23 lost and 16 absent against checkpoint 54; assigned) |
  | `2e043e0` (checkpoint 56), server mode, harness of batch C | `blaze-2e043e0-daemon` | 210 of 212 counted | **2,867 of 2,871 counted** (the 4 lost are ruling D16's; 0 lost and 2 gained against checkpoint 54; the regression of 55 is gone) |
  | `084c8c44` (checkpoint 57b), server mode, harness of batch C | `blaze-084c8c4-daemon` | 210 of 212 counted | **2,867 of 2,871 counted** (the 4 lost are ruling D16's; 0 lost and 0 gained against checkpoint 56) |
  | `084c8c44` (checkpoint 57b), one process, harness of batch C | `blaze-084c8c4` | 175 of 212 counted | **2,748 of 2,871 counted** (120 lost and 3 absent against the baseline, the known one-process set; 0 lost and 1 gained, `ui_test#test_version_nobuild_announce_rc`, against checkpoint 54's one-process run `blaze-2a0c6b0`) |

  With the 20 JVM-bound functions out of the denominator (the user's ruling; harness batch C,
  audited, installed 2026-12-04; recounts of the two labels above, not runs under the new
  scripts): server mode 2,866 of 2,871 functions and 209 of 212 targets; one process 2,748
  of 2,871 and 175 of 212. Three of the 20 are doubtful by the audit and named in
  docs/upstream-tests.md.

  Failures of the last runs by family: `~/.cache/blaze/work/root-runs/8ecc520-failures/by-family.tsv`
  (one process) and `8ecc520-daemon-failures/by-family.tsv` (server mode).
- **Referee guard** at checkpoint 48 (labels `guard-0e909d4`, `guardd-0e909d4`, the commit's own
  binary, against `blaze-ef66f55e904e.referee4`): one process 13,852 matching of 13,858,
  regressed 0; daemon 13,858 of 13,860, regressed 0.
- **Coverage map after checkpoint 39** (`docs/coverage/README.md`): about 86k ± 15k lines of
  needed Java not ported or not marked, 13k of them out of scope. To be regenerated.

## Running (Opus implementers, one thread each; assignments of 2026-12-02)

| Thread | Doing now | Then |
| --- | --- | --- |
| Incremental builds (I3) | D7 measurements (heap handles per owner, stages 1-4), soak | group 3 and lifting the fail-safe; cluster `incremental-evaluation` |
| Execution 2 | report of items 1-4; Skymeld overlap percentage below 100; the extra package without incrementality tracking | clusters `execution-and-action-graph`, `sandboxing-and-local-exec`, `include-scanning` |
| Remote 2 | TLS early-answer check; round-10 response (ordered pool, lease extension) | cluster `remote-execution-and-caching` |
| Query | query test harness run; ProtoOutputFormatterCallbackTest | PreciseAspectResolver; clusters of the native rules (Android/Apple/ObjC/proto, C++, Java, Python, native aspects) |
| Rewinding, configuration | RewindingTest run; IS-3; listener events as Java's | clusters `configuration-and-transitions`, `action-rewinding`, `concurrency`, `base-libraries`, `vfs-and-hashing` |
| Sweep | report of items 1-3 (regex lookaround, workspace rules log); value printers | the `unported!` table; cluster `profiler-and-metrics` behind flags |
| Server 2 | report (java.log, worker request handler); `android_common`; LocalHostCapacity | cluster `workers`; `unported!` sites of packages, repositories, engine, commands |
| Analysis 2 | build-metrics event for every command (22 tests) | `ctx.actions.map_directory`; two provider printing differences; cluster `analysis-core` |

## Next, in this order

1. Checkpoint 48 (running), then the harness batch commit once its re-check passes, the new
   oracle baseline (three runs) and suite runs of `8ecc520` (bridge) and the newest checkpoint
   in both modes on a quiet machine. Best measured so far: server mode at `38cd662`, 2,803 of
   2,878 (old baseline).
2. Reviews: Skymeld, debugger and materializers (running); then incremental builds round 3,
   rewinding round 4, patches round 2, WebAssembly round 2, remote round 10; then first
   reviews of what the clusters bring (`mobile-install`, cycle reporters, native-provider
   equality, lease extension, workspace rules log, worker request handler, java.log).
3. The server as the default: after the incremental review passes and the D7 memory figures
   hold in a 300-round soak; then a daemon recording with zero failing items.
4. The next referee change with D1, D2, D3 (audit condition K4); a referee guard at each
   checkpoint against `blaze-ef66f55e904e.referee4`.
5. A new accepted commit when every area has a PASS: clean-checkout score in daemon mode
   including workerd, test gate with name maps, auditor approval, baseline move.
6. Process rules: at most three Fable agents; implementers under the CPU, memory and Cargo-slot
   limits; nothing but small notes under `/tmp`; delete only what you created; agents do not
   run `scripts/upstream-tests/run` and do not touch the git index; a number from a comparison
   tool enters README or this file only in the auditor's wording.

## The user's priority (2026-12-03, 23:20)

Unported sites to zero, then unported code to zero; code that only makes sense on a JVM is
not ported (proposed by the owning thread, ruled by root, listed in `docs/not-ported.md`);
console text exactly Bazel's, but as the last thing. Rules and the crate-to-thread table:
`~/.cache/blaze/work/root-runs/briefs/priority-1203.md`.

| Measure | 2026-12-03 23:27 | checkpoint 55 (`8a38014`) | checkpoint 56 (`2e043e0`) | 2026-12-04 06:21 (working tree, not reviewed) |
| --- | ---: | ---: | ---: | ---: |
| `unported!(` in `crates/` (334 in production code and 60 in test code at 23:27, by the sweep thread's census) | 394 | 300 | 198 | 171 |
| `unimplemented!(` in `crates/` (test mocks of Java interfaces, but for 6 in blaze_protos at 23:27) | 183 | 147 | 143 | 128 |
| Ignored tests (tests of ported classes that do not run). The `grep` count of `#[ignore]` is shown; the audit at `2e043e0` counted 1,515 tests with macros expanded, of which 202 are ruled not applicable | 1,300 | | 1,374 | 1,366 |

Crates at zero sites in the working tree at 06:21: blaze_query, blaze_query_engine, blaze_cquery,
blaze_starlarkdocextract, blaze_actions, blaze_cc_features, blaze_shell, blaze_buildtool,
blaze_remote, blaze_options, blaze_optdefs, blaze_bep, blaze_events, blaze_protos, blaze_vfs.
Most left (`unported!`): blaze_exec 33, blaze_analysis 23, blaze_packages 19, blaze_sky_top 18,
blaze_runtime 13, blaze_repo_rules 10. `unimplemented!`: blaze_skyframe 104 (test mocks),
blaze_packages 11, blaze_exec 9. 
Ignored tests, by the audit of 2026-12-04 at `2e043e0`
(docs/reviews/2026-12-04-audit-ignored-tests.md, **STOP** on three S2 findings: a
mistranscribed expectation behind an ignore, seventeen ignores over known differences from
Java, and 114 Java tests of six ported classes with neither port nor placeholder): of 1,515,
635 need nothing built (69 duplicates of tests running elsewhere, 292 whose named blocker
exists, 274 unwritten), 202 wait on one test rule class provider (`MockRule`, `TestAspects`,
test fragments; nothing of it exists; the query thread builds it), 106 on the restart model,
83 are protobuf-java's text-format tests, and 202 are ruled not applicable (docs/not-ported.md,
"Tests ruled not applicable"; root refused 11 of the proposals). The work is handed out in
the threads' brief (section of 06:42).

| Other measures | |
| --- | --- |
| Needed Java without a port, at `b02f625e` (checkpoint 57o; `scripts/coverage/java-map build` on a `git archive` of the commit; output in `~/.cache/blaze/work/root-runs/map-57o/`, the list by crate in `root-runs/map-57o-needed.tsv`) | 54 files outside the ruled-out serialization cluster: 345 lines in 12 files with no marker, and 173 methods with a body and no marker in 42 partly marked files (those files have 2,798 lines in all). At `2a0c6b0` the same measure gave about 4.1k lines (416 in 15 files, about 3.7k in 535 methods of 204 files). An unmarked method is not always unported: the owners classify each row (marker missing, to port, or a `docs/not-ported.md` row), asked 2026-12-22, 16:53 |
| The same measure at `d371a833` (checkpoint 57r; `scripts/coverage/java-map build` on a `git archive` of the commit; output in `~/.cache/blaze/work/root-runs/map-57r/`) | 6 files outside the ruled-out serialization cluster (54 at 57o), with 11 methods that have a body and no marker: the engine's `AbstractParallelEvaluator` (13 of 20 marked), `ParallelEvaluator` (8 of 10) and `ParallelEvaluatorContext` (20 of 21), which wait on the restartable mode's remaining steps; `MultiExecutorQueueVisitor` (all 9 marked, one `unported!` site names it); `ThreadSafety` (annotations, no method); `DummyCppIncludeScanningContext` (16 lines, one method, staged in the execution owner's step 5b-2). An unmarked method is not always unported, and a marked one is not proof of a faithful port: the map counts markers. |
| Guard and suite at `d371a833` (checkpoint 57r; binary `~/.cache/blaze/work/root-runs/blaze-d371a83`; outputs `guard-d371a83.out`, `blaze-d371a83-daemon.log` and `.check` in the same directory; suite label `blaze-d371a83-daemon`, server mode only) | Guard, one process: 145,412 matching and 58 allowed of 145,505; server mode: 145,418 and 56 of 145,507. Both read `result: FAIL` on the known `re2/outputs` row (6 rows regressed against the recorded baseline), as at 57p (`d817304`): the two outputs are equal line for line. Suite: 220 of 237 targets pass and 17 fail; functions 2,871 pass, 3 skipped, 33 fail; `C2 ok, C3 ok, NA ok`; the failing set is the same as at 57p. The one-process suite was not run. |
| The same map's other classes, not counted above | remote analysis caching 13.1k lines (out of scope, ruling of 11-19); JVM-only 49 files; other operating systems 32 files; Starlark interpreter (starlark-rust by decision) 91 files |
| `PORT: skipped` comments (1,484 at `2a0c6b0`), audited (docs/reviews/2026-12-03-audit-port-skips.md) | 119 hide observable behaviour (3 S1, 70 S2, 46 S3; nearly all a profile task or a `java.log` line) and 23 are unsure: all now sites of their crate's owner; 1,342 valid |

## The largest item left: the evaluator's restart model

Bazel's evaluator restarts a function when a dependency is missing; Blaze's evaluates the
dependency on the spot and blocks the caller (root's decision D5 of 11-19, withdrawn 12-04).
Under it: the dependency-resolution STOP (P1-1), the unported CPU-bound analysis semaphore,
the stall gate and its regressions, thread counts that grow with the graph, and the sites
`getState`, `dependOnFuture`, external deps, partial reevaluation (87 ignored tests). Ruled:
first a deferring lookup in the present engine (4 to 6 thread-days, closes P1-1 and the
semaphore), then the port of Java's model in stages by function family (28 to 42 thread-days
by its owner's estimate; plan in `docs/skyframe-restart.md`, reviewed before code). Note:
`~/.cache/blaze/work/i3/restart-model.md`.

## Waiting on the user

- **Disk**: answered by the user on 2026-12-22 ("go ahead"). Root removed the 27 stored suite
  binaries of runs up to 12-04 and the three November binary stores (`int-bin`, `bin-copies`,
  `bin-config`) at 17:24 to 17:26; the owners' old probe outputs under `work/config-cluster`,
  `work/debugger-fix` and `work/exec-6` are deleted by root from the lists the owners write
  today. Still not root's to delete and not asked: `~/.cache/blaze/work/blaze-lite-workerd`
  (about 21 GB) and `~/.cache/blaze/work/lattice-perf` (about 14 GB), not made by this port's
  threads. /home had 102 GB free at 17:27 with builds running; the 150 GB line of AGENTS.md is
  not met. Details: `docs/decisions.md`, entry of 2026-12-22, 17:27.
- Ruling D16 (X.509 v1 certificate chains are refused; 4 suite functions): keep or overrule.
- Whether the vendored starlark-rust crates' own unit tests may be run (the command was
  refused by the permission check; AGENTS.md forbids bare Cargo and a separate target
  directory).
- Usage: the weekly allowance ran out in about four hours on 2026-12-02 with nine implementers
  and three reviewers; say if fewer should run.
- Licences, added 2026-12-13: root approved copying protobuf 33.4's own test protos
  (`unittest.proto` and seven others, from the repository cache, headers intact) into
  `crates/blaze_protos/proto-test/` as test inputs for 81 ignored text-format tests; not yet
  done. Say if they should stay out of the repository.
  Since 07:55: the nine sources stay out until you answer. What root has allowed in their
  place is one generated file, a descriptor set made by a protoc 33.4 that the oracle built
  from the repository cache (73 KB, no comments or licence text, with a provenance file
  and a README naming protobuf's BSD-3-Clause licence), read by tests only; it is staged,
  not yet in the tree. One more file waits on the same answer: protobuf 33.4's own
  `descriptor.proto`, to replace the older copy bundled with the `protox` crate (finding
  F14, masked: no Blaze output uses the fields that differ).
  Corrected 09:22: the generated file now has eleven inputs and 95 KB (sha256 `3eed19e0…`).
  Since 09:40 it is in the tree, and in checkpoint 57i, under
  `crates/blaze_protos/tests/data/test_protos/` with its provenance file and README.
- For your information, found 2026-12-13 10:23: every test that builds through the
  `blaze_buildtool_testing` harness has fetched module files from https://bcr.bazel.build/
  since the harness was written on 2026-11-26 (it used the oracle's real `@bazel_tools` and
  set no registry; Java's harness gives its modules as local overrides and asks no registry).
  The requests are those any Bazel build makes; root knows of nothing about you or the project
  in them but has not read their headers. Since 10:26 every thread's test runs go with
  `BLAZE_NO_NETWORK=1` (`scripts/cargo-capped`: loopback only), the affected targets are held,
  and the execution thread ports the Java harness's module setup. A test that still reaches
  outside under the old way of running will be named here.
- A question on the same subject (2026-12-13 10:35): every oracle or Blaze probe that starts a
  server on a workspace asks https://bcr.bazel.build/ for module files (184 to 211 files per
  start in the execution thread's profiles of today), with or without a lockfile, because the
  real `@bazel_tools` names eleven modules. That is what real Bazel does on any machine, and
  the project has always run the oracle so; root has ruled that probes go on as before. Say
  if you want probes moved to a local copy of the registry instead (it would change the
  registry URL wherever one is printed, on both sides).
- A swap refused in a thread (2026-12-13 12:14): the sweep thread's session permission check
  refused its step `BLAZE_NO_NETWORK=1 scripts/try-swap-test -p blaze_protos -p blaze_optdefs
  -p blaze_shell <3 staged files> -- -p blaze_protos` twice (the first try had a `timeout`
  wrapper, the second was plain). Root did not run it in the thread's place and the thread
  did not reshape it. Staged and waiting in `~/.cache/blaze/work/sweep-2/stage/row5/`:
  `build.rs` (the one `unported!` the proto generator writes becomes `unreachable!`),
  `build_language_options.rs` (an ignore text citing the not-ported row of `3a59d2f2`),
  `java_process.rs` (JDK 25.0.1 line markers). The thread reads and stages only until you
  allow `scripts/try-swap-test` in that thread (or say that root may run the step).
- A tool refused in a thread (2026-12-13): the remote thread's session permission check
  refused that thread's own diagnostic script `scripts/remote/diag-test-run`. Root dropped
  the run and did not run it in the thread's place. It is reopened only if you approve it
  in that thread or add a permission rule.
- Licences, added 2026-12-13 09:22: the engine's worker pool
  (`blaze_util::concurrent::fork_join_pool`, in checkpoint 57i) follows
  `java.util.concurrent.ForkJoinPool` of the JDK in behaviour; its structure is Blaze's own
  (from the documented contract and the oracle's order), and the JDK 25.0.1 source was read
  for two fixes, whose lines it cites (wording corrected 11:53 after the owner's account).
  It belongs to the OpenJDK list below. Added 11:06, same list: the downloader's Digest and proxy
  authentication (`blaze_repo_fetch`, `jdk_http_auth.rs`, following the JDK's HTTP
  authentication classes), the URI and URLDecoder ports as brought to JDK 25, and
  `blaze_util::java_class`. Added 12:4x: `java.util.Random` in
  `blaze_build_config/tests/consistency_test.rs` (test code) and the `java.io.File` path
  rules in `blaze_shell/src/java_file.rs`, both read from the JDK 25.0.1 source. Nothing of JDK source text is copied; behaviour and message
  texts are followed and lines are cited. Also `blaze_repo_fetch`'s `socket_transport.rs`
  (where the JDK puts its own proxy header) and the whole `java.net.URI` parser in
  `blaze_bzlmod_model java_uri.rs`, each read from the JDK 25.0.1 source and cited by line.
  Also the SOCKS4 and SOCKS5 proxy code in `socket_transport.rs` (in the tree since 12:45).
  **Correction, 12:59: the sentence above, that nothing of JDK source text is copied, was
  not true at checkpoint 57j.** The skew reviewer found the JDK's own comment lines, word for
  word or nearly so, in `java_uri.rs` (about 45 lines), `java_file.rs:51` and three places of
  `consistency_test.rs` (`docs/reviews/2026-12-13-jdk-version-skew-recheck2.md`, N4; no code
  was found copied). The lines are being replaced by Blaze's own words, and the owners of
  the other JDK-following files are reading theirs for the same; but the copied comments are
  in the pushed history of the private repository (`e9959782` and after). Whether that
  history needs anything done to it is yours to say; root rewrites no history on its own.
  **Wider, 13:08:** a read-only pass with the new `scripts/jdk-comment-overlap` over 66
  JDK-citing files of the sweep thread's crates and four others judged 290 more comment lines
  to be JDK wording (`~/.cache/blaze/work/sweep-2/reports/jdk-comment-overlap.tsv`, positions
  only): 222 in `blaze_util` (the regex engine, 111 of them in its matcher and parser, and
  about 100 in its tests, which follow the JDK's `RegExTest`, a GPL-2.0-only file), 25 in
  `blaze_protos` (`jdk.rs`), 22 in `blaze_optdefs` (the cgroup reader and its tests, which
  follow HotSpot and JDK test files, GPL-2.0-only), and a few each in six other crates; 32
  more were found and reworded in the downloader, 2 in `blaze_bzlmod_model`. These have been
  in pushed history since November. A new implementer (`jdk-comments-1`) rewrites them,
  comments only. The tool compares comments, not code; whether code was followed more
  closely than "behaviour and line" anywhere has not been measured.
- Licences (raised 2026-12-04; root is not a lawyer and has decided nothing): to behave as
  Bazel does on a JVM, parts of the tree are ports of OpenJDK sources, not of Bazel's:
  `java.util.regex` (the matcher, `blaze_util::java_regex`), `java.util.HashMap`'s iteration
  order and tree bins (`blaze_util::java_hash_map`), HotSpot's cgroup reading, pieces of
  `java.util.logging` formatting; and test inputs taken from the JDK (`RegExTest` cases,
  `POSIX_ASCII.java`, `POSIX_Unicode.java`, `GraphemeTestCases.txt`) and the Unicode
  database (`GraphemeBreakTest.txt`). OpenJDK's library classes are GPLv2 with the Classpath
  exception and its tests GPLv2; Bazel is Apache 2.0. While the repository is private this
  changes nothing; if it is ever published, those files probably carry OpenJDK's licence.
  They are in modules of their own. Say if you want a list with headers, or another route
  for any of them. Added 2026-12-13: `blaze_protos::jdk` (the scanner and hex conversion of
  `Double.parseDouble`, ported from `jdk/internal/math/FloatingDecimal.java` of JDK 25.0.1,
  whose `src.zip` was already on disk from Bazel's own test toolchain; nothing was fetched
  and no JDK file is in the repository), for the error texts and values of JSON number
  parsing.

Answered on 2026-12-03 (docs/decisions.md): old runs may be deleted (done, 135 GB free); the
JVM-bound suite functions leave the denominator (next harness batch, audited); console text
exact but last.
- **New 2026-12-12.** (a) Two reviews of the other agent's performance commits returned STOP
  (`docs/reviews/2026-12-12-performance-commits.md`, `…-performance-engine.md`): one S1 in the
  engine (a helper thread can write into a stack frame its parent has left), one S1 and three
  S2 outside it; all assigned and being repaired in the tree, none yet re-checked. Root kept the
  commits' data layout and ruled their memory limiter a facility of its own (flags honoured, no
  identity-carrying cache dropped during analysis). Reverse if you see it differently.
  (b) Root ruled the JDK XML scanner's buffer arithmetic not ported (a difference only for a
  malformed `test.xml` with a bad byte in a window of a few bytes); 800 to 1,000 lines otherwise.
  (c) An implementer fetched seven Xerces source files from the public OpenJDK repository
  without asking first (no project data in the requests); the rule was repeated to all.
  (d) The new `NOTICE` names Bazel and starlark-rust but not the OpenJDK-derived parts; the
  licence question above is still yours. The sweep thread's table of what was read and what
  was ported from it is in `docs/decisions.md` (18:38): the regex engine comes from sources
  under GPL-2.0 with the Classpath exception; its tests, and the cgroup reading in
  `blaze_optdefs/src/common/container.rs` with its tests, come from GPL-2.0-only files (JDK
  tests, HotSpot).
  (e) The systemd user manager started no new unit from about 18:29 until the reboot at
  20:08: `uresourced` called `SetUnitProperties` on `t3code.service` about 1,270 times a
  second and the manager never served its job queue. Root had made two `daemon-reload`s and
  a test scope just before; whether they set it off is not shown, and root does not repeat
  them. If it happens again: `systemctl --user kill uresourced.service`.
  (f) Oracle records run in a scope outside the agents' slice (`scripts/oracle/record` wraps
  itself with `systemd-run --scope`; `scripts/cpu-cap` routes services only), so the two-core
  quota has never counted them. Root's fix was taken out again with the stall; open.
  (g) Pushing works again since about 21:15 (it was blocked after the 20:33 reboot).

## Reviews (docs/reviews/, Fable 5.2, read-only)

| Area | Last round | Verdict |
| --- | --- | --- |
| Referee and gate scripts | 2A; audit 3 batch A (upstream harness) | PASS |
| Integrity audit (whole) | 2B | PASS; baseline move approved |
| Evaluator (blaze_skyframe) | 2 | PASS |
| Loading, query, Starlark bridge | 3 | PASS |
| Actions, action keys, C++ feature engine | 2 | PASS |
| Bzlmod, repositories, downloader, client | 4 | PASS |
| Analysis, configuration, cquery/aquery | 3 | PASS |
| Execution, sandbox, build driver | 4 (at ef66f55) | PASS |
| Remote cache and execution, HTTP cache, downloader, repo contents cache | 10 (at 9266a37) | PASS (J1 closed; four open items, not blocking) |
| Comparison tools; referee batches 3 and 3b | 2026-11-26 | PASS |
| Byte strings | 2 (at 780fceb) | PASS |
| Incremental evaluator I1; key equality I2 | at 5f68157 | PASS |
| Incremental builds I3 (kept graph, `--watchfs`); heap ownership | 4 (at 5611029) | PASS (open: S2-3 to S2-5) |
| The stall gate and the overlap percentage | 6 (at 8a38014) | PASS (open, not blocking, both old and under a non-default overlap: R6-1, with about 56 or more top-level targets below overlap 100 the actions under a shared dependency run one at a time; R6-2; P2-3) |
| Removal of the remote fail-safe (kept graph with a remote or disk cache) | 1 (at 2a0c6b0) | PASS |
| Server and client; idle tasks, `info`, binary identity | at ce81d5a | PASS |
| Loading, macros, Starlark front end | 2 (at 5f68157) | PASS |
| Java rules and configuration; path mapping, analysis failures, validation aspect | at ce81d5a | PASS |
| Commands and options; vendor | at e476a59 / 374c631 | PASS |
| Execution: workers, tests, cgroups, sandboxes, dynamic execution | at a673e29 | PASS |
| Reporting, build events, metrics; extra actions | at 38cd662 | PASS |
| Build Event Service client | 2 (at dad60f0) | PASS |
| Coverage | 2 (at e476a59) | PASS |
| Query formatters, genquery, SkyQuery | 4 (at 8ecc520) | PASS |
| Action rewinding, include scanning, `testing.analysis_test`; the evaluator's claim of unfinished deps | 6 (at 94787e8) | PASS (open: EV-3) |
| Hash functions; `starlark_doc_extract`; `--proto:rule_classes`, Android and J2ObjC fragments, feature flags; auto output filter | 1 (at 8ecc520) | PASS |
| WebAssembly in repository rules | 2 (at 0e909d4) | PASS |
| Interpreter patches 0066-0069, 0075 | 3 (at a3071cd) | PASS |
| Workspace rules log; regex lookaround; server-mode java.log; RemoteLeaseExtension | 1 (at a3071cd) | PASS (open: X-1 to X-3, L-1 to L-3, R-1) |
| Multi-command test fixture, ConfigCommandTest, DumpCommandTest, `dump` over a kept graph | 1 (at 8ecc520) | PASS |
| Materializers (dormant dependencies) | 2 (at ebfc600) | PASS |
| `mobile-install`; `dump --skyframe=value` and `summary`; request log masking; cache-hit listing order | 1 (at 0e909d4) | PASS |
| Native providers (equality, hash, repr, `debugPrint`) | 3 (at 94787e8) | PASS (open: P-9, `print()` of an unfrozen `Args` with `map_each`) |
| `ctx.actions.map_directory` | 2 (at 94787e8) | PASS (MD-1 to MD-3 closed) |
| Build-metrics event for every command | 2 (at 94787e8) | PASS |
| `transition.and_then` | 1 (at 94787e8) | PASS (open: T-1, T-2) |
| Cycle reporters | 2 (at ebfc600) | PASS (C-3: the order with a top-level Starlark aspect is a declared deviation) |
| Skymeld (merged analysis and execution) | 3 (at 94787e8) | PASS (open: R3-1, the BEP of a conflict on the path without Skymeld; the stall gate is with the incremental review) |
| Server lifetimes (action cache, sandbox module, `info` order) | 1 (at 94787e8) | PASS (open: L-1 to L-3) |
| Wiring of `--max_computation_steps` and package step counts | 2 (at 5611029) | PASS |
| Thread dumps (SIGQUIT, `--experimental_enable_thread_dump`) | 1 (at 5611029) | PASS |
| Starlark CPU profile | 2 (at 2a0c6b0) | PASS |
| Java's HashMap with tree bins; the syscall cache family | 1 (at 94787e8) | PASS (open: HM-1, HM-2) |
| Execution graph log | 2 (at 2a0c6b0) | PASS |
| Google credentials; Merkle-tree in-flight deduplication | 2 (at 2a0c6b0) | PASS (open: GC-4, stdin of the credential executable) |
| Tag values in MODULE.bazel; aspect integers | 2 (at 2a0c6b0) | PASS |
| Starlark debugger | 4 (at 94787e8) | PASS |
| Interpreter patches 0080-0085 | 2 (at 2a0c6b0) | PASS |
| Interpreter patches 0086-0096 (call order, UTF-16 flag, callable lookup, flag-controlled parameters, provider calls) | 3 (at 2e043e0) | R1-2 and R1-4 PASS; R1-1 STOP (what was not in at the snapshot, two more undeclared native providers, two argument cases) |
| `print()` of an unfrozen `Args`; `ctx.created_actions()` | 2 (at 8a38014) | PASS |
| Starlark step counting (interpreter patch 0074) | 1 (at ebfc600) | PASS |
| Audit: every site removed since checkpoint 54 without a plain port (240 sites) | 1 (at 2e043e0) | PASS (three S2 assigned: a cast Java catches, a guessed nesting limit in `proto.encode_text`, a silent fileset branch) |
| Audit: every ignored test (1,515) | 1 (at 2e043e0) | STOP: S2-1 (an expectation mistranscribed from Java, the ignore blaming Java), S2-2 (seventeen ignores over known differences from Java; one an S1 candidate, a test.xml Java accepts and Blaze rejects), S2-3 (114 Java tests of six ported classes with neither port nor placeholder) |
| Remote output service; Semaphore, rate limiter, `java.util.Formatter`, CPU-bound semaphore | 1 (at 8a38014) | PASS (open: F1.1, F1.2, F4.1, F4.2) |
| Interrupts (status after an interrupted evaluation; during Starlark evaluation); SIGQUIT dump | 2 (at 2e043e0) | STOP on new cases: I1-1 (a cancelled evaluation printed as a Starlark error in four more places), I1-2 (SIGINT during a cquery `format` function crashes the server; its step limit is not ported); F2.1 as reported is fixed |
| Native error prefix, native tree deletion, `WindowsOsPathPolicy` | 2 (at 2e043e0) | PASS |
| Dependency resolution on the state-machine driver; the engine's deferring lookup | 2 (at 2e043e0) | STOP: D-1 (a throw without `-k` while a deferred dependency finishes on another thread crashes the server: 7 of 30 runs of the reviewer's probe); P1-1 and P1-2 fixed |
| Command profilers (cpu, wall); `OutputArtifactConflictTest` port; Java charsets for `info`; `StarlarkRuleContextTest` and `StarlarkRuleImplementationFunctionsTest` ports | 1 (at 2a0c6b0) | PASS (F4-1 blocks the commit that deletes a placeholder of `TestActionBuilderTest`; F4-2: the second class is 25 of 153 cases) |
| Audit of `PORT: skipped` comments; the default profile's task names | 3 (at 2e043e0) | STOP on R4-3 (on a later command three task names are missing); a first command has 901 of the oracle's 906, the five being the declared ones |
| Skyfocus | 3 (at 2e043e0) | PASS (open S2: the re2 graph differs by one kept rdep) |

Open items the reviewers left as non-blocking are listed at the end of each report.

## workerd (third project, user request)

**Fixed in the working tree at 07:38 (not in a checkpoint, not reviewed): a compiled pattern
is shared, and workerd's cquery runs at a 3.1 GB peak in 78 s and equals the oracle on 38,892
of 38,892 and 4 of 4 items.** The regression as found at 07:30: since checkpoint 51 Blaze could
not analyse workerd inside the recorder's 12 GB. The guard on checkpoint 56 passed brotli and re2 in both modes
and had its workerd recording killed by the memory limit; `cquery deps(...)` alone shows it
(checkpoint 50's binary: 71 s, 6.5 GB peak; checkpoints 51, 54 and 56: killed at 12 GB). Cause:
copying build options deep-copies every compiled `--per_file_copt` pattern (the regex change
of checkpoint 51; workerd has 56 filters). With the sweep thread, ahead of everything. workerd
is in every guard from now. What follows is the state of 2026-11-18.

On the untouched checkout, with the binary of the tree that became `2574fef` (not a
clean-checkout binary, not a referee recording): `blaze build //src/workerd/server:workerd`
exits 0 with Bazel's summary line (9,713 processes: 3,333 internal, 6,379 linux-sandbox, 1
local); `bazel-bin/src/workerd/server/workerd` has the same sha256 as Bazel's (cdedf3f9…,
hashed by root from both output bases); query 46,371 of 46,371 and cquery 38,892 of 38,892
under the referee protocol. aquery was last compared on the ASCII-README copy (13,416 actions,
13,160 identical, 256 allow-listed runfiles keys) and not rerun since. Details:
`docs/workerd.md`.

## Not accepted yet

Everything after `ef66f55`: workerd fixes, Starlark aspects, the byte-strings migration, the
remote round-2 fixes. Last test gate on an uncommitted tree: 6,601 pass, 6 fail (all in
`crates/blaze_remote/tests/remote_execution_service_test.rs`). Tag `v0.1.0` (5a4e4a0) marks
this state; it is not an acceptance.
