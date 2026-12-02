# Audit of harness batch B (upstream-test harness)

Date 2026-11-27. Regression auditor (Fable 5.2), read-only. Subject: the uncommitted working
tree on HEAD `8e10c3af` of `scripts/upstream-tests/{run, ut_common.py, prepare, compare,
test_run.py}` and `docs/upstream-tests.md`, the cache deletion and the reparse of
`blaze-8ecc520` and `blaze-8ecc520-daemon`. Fixer's report:
`docs/reviews/2026-11-27-harness-batch-b.md`. My scratch: `~/.cache/blaze/work/audit-harness-b/`.

## Verdict: PASS, with conditions C1 to C6

No finding changes a recorded count. Two findings are S2 (H-1, H-2): neither is reachable in a
count today, and C2 and C3 guard them until they are fixed. I recommend fixing both before the
new baseline is recorded, so the baseline and every later run share one harness hash.

The verdict is bound to these files (sha256 of the working tree, unchanged from my first to my
last read):

| file | sha256 |
| --- | --- |
| `scripts/upstream-tests/run` | `0fcf05b7ff0fb1e2fb4655b18ab26460f9ac10c6f134fa16a3ea6eff0b217dc4` |
| `scripts/upstream-tests/ut_common.py` | `2c8bd515434315ae944b30c0d575bedc8587ad2e993eaa834aab99600ae9960c` |
| `scripts/upstream-tests/prepare` | `0f70e7564fbe9eabd54849c37a2f3147a90e84ea1b1df58764055243787fa5ad` |
| `scripts/upstream-tests/compare` | `96973419fdc00d75341c470024358cdfe54e67ab62802e453a7ab3ad54bda3b1` |
| `scripts/upstream-tests/test_run.py` | `01a80994be42af4bc66c06f4baab26e223c9bbbc2247452e0f67f03de6219f5b` |
| `docs/upstream-tests.md` | `a68b156be92de06b18f530de6f7de6faef716f2ad4cbe120324404a2f0828ba6` |
| `docs/reviews/2026-11-27-harness-batch-b.md` | `6e359b6cde4cb3d4ad872eb411068ae97f69c943b908dd6b5a4781887ee6be2a` |

`docs/upstream-tests.md` also holds root's own correction note (after line 112); I audited only
"Method" and "Harness problems". One sentence there is wrong, see H-1.

## Findings

### S1

None.

### S2

**H-1. The wrapper cuts off a timed-out test's own SIGTERM handling.** The doc and
`TEST_CACHE_DOC` say the test runs "exactly as test-setup.sh would". On a timeout it does not.
`test-setup.sh:226-230` sends SIGTERM to the child's process group, then waits for the child
(`:301-306`) and only then sends SIGKILL (`:310`). Without the wrapper the child is the test
itself (bash execs it in the subshell), so the test's handler runs to its end. With the wrapper
the child is the wrapper, which has no trap and dies at once, so the test is killed
immediately.

- Evidence: the pinned `test-setup.sh` with a test that traps TERM and needs 2 s. Direct:
  `handler start`, `handler done`, marker file written. Through the wrapper: `handler start`
  only, no marker, one copy left in `actions/`.
- Effect on counts: none. A timed-out shard is `TIMEOUT` either way, and the functions that
  finished are already in the XML and the log.
- Effect on logs: a timed-out shard loses what unittest.bash prints in `__test_terminated`
  (the `-- Test log:` dump of the hanging function and `<fn> FAILED: terminated by signal`).
  That is 1,144 bytes in `oracle-9.3.2-run2`, `external_integration_test` shard 1, and it is
  the text `scripts/ut-analysis/classify` reads to give a timeout its cause.
- It is also why "a test that a timeout kills leaves its copy behind".
- Fix: `trap : TERM INT HUP QUIT` in the wrapper (bash then waits for the test, deletes the
  copy, passes the exit code), plus a unit test against the pinned `test-setup.sh`.

**H-2. The log fallback can count a pass for a function that did not pass.** The stated rule
"a FAILED line wins" holds only when each line has its own start line. `parse_log` clears
`started` after the first result line, so a later `FAILED` for the same name is ignored.
Constructed logs (`~/.cache/blaze/work/audit-harness-b/logs/`):

| log | result |
| --- | --- |
| `** test_a ***`, `PASSED: test_a` inside its own output, then the real `FAILED: test_a`; XML broken | `test_a` pass (log) |
| same for absltest: `[ RUN ]`, `[ OK ]`, `[ FAILED ]` | pass (log) |
| failing `test_a` whose dump holds `** test_b ***` and `PASSED: test_b`; XML intact, lists only `test_a` | `test_b` pass (log), though it never ran in this shard |
| failing `test_a` whose dump holds a start line of an unknown inner test | `test_a` has no result (absent, not lost) |

The other attacks fail as intended: a `PASSED` line of another function without a start line,
a name outside the sources, a fail followed by a started pass, trailing text, and a function
killed after its `PASSED` line (it had finished).

Masked today. No shell test source at the pin contains `PASSED: ` or `** test_`. Of 3,033
source-defined names, all but one are reported by some XML, so there are no heredoc inner
test functions. My reparse of copies of eight labels (four oracle, four Blaze) gives 0 passes
with source `log`. Fix: a `FAILED` line for an allowed name always counts, and `started` is
not cleared by a `PASSED` line; add the four cases above to `test_run.py`.

### S3

- **H-3. The cost of per-action isolation on a full run is not measured.** My two oracle runs
  (below) took 2.7 and 4.0 times the baseline's summed shard time and passed. The machine was
  loaded (load average 37 to 57, another agent's Cargo unit at its memory cap), and
  `bazel_repository_cache_test` passes its own `--repository_cache`, so I cannot charge this
  to isolation. Timeouts from a cold repo contents cache stay a risk for both binaries (C5).
- **H-4. The memory note's `max` and `oom_kill` are counts for the whole subtree.** In my run 1
  the note printed `max +1363427`. All of it came from another agent's `cargo test` unit at
  its own 10 GiB `MemoryMax`; the slice's `memory.events.local` showed `max 0`. So `max +M`
  does not mean the agents' slice reached its limit, and it includes the run's own unit.
  `high` is nearly all local (40,128,241 of 40,129,072) and is the usable signal. Suggest also
  storing `memory.events.local`.
- **H-5. A second `rerun-unmeasured` replaces the first result of each function.** A function
  that failed alone can be rerun until it passes. It stays out of the totals and `compare`
  lists the run stamps, so it is visible, but not flagged.

### S4

- `--sandbox_writable_path` covers all of `test-repo-caches`, so a test could write the
  `prepared` snapshot or another action's copy. No test at the pin leaves its own directory
  (`REPOSITORY_CACHE` is used only at `testenv.sh:333` and `test_base.py:94`). Hardening:
  make `prepared` read-only.
- `run --fresh` deletes the old results before `setup_test_cache` can refuse a file system
  without reflinks. `_rmtree(check=True)` inside `finally` can abort a run before
  `results.json` is written.
- The doc says a copy takes "about 0.2 s"; the fixer measured 0.05 s warm.
- `corpus/upstream-tests/README.md` still describes the shared tests' cache (protected path).
- `/home` has 103 GB free, below the 150 GB mark for `scripts/clean-target`.

## Answers and evidence

**1. Cache isolation.** Unit tests: 30 passed. With the pinned `test-setup.sh`, a test sees the
same `$0`, arguments (spaces, empty, `*`), working directory, open descriptors, signal masks,
umask, sharding variables and exit code (7 passed through). It sees three differences besides
the cache path: `SHLVL` is one higher, it is no longer its process group's leader, and its
parent is the wrapper. No test at the pin reads any of them (grep for `PPID`, `getpgid`,
`killpg`, `setsid`, group kills: none). Signals reach the test, but see H-1.

- Reflinks are separate inodes, so a test cannot alter the prepared entries through its copy.
  After my runs the outer cache has 701 entries and `test-repo-caches` is empty.
- Without reflinks the run is refused before any test starts; inside a test a failed copy
  prints `REPO_CACHE_WRAPPER_ERROR` and fails that test (C3 checks for it).
- A killed test's copy stays until the run ends; `finish_test_cache` and the next run's
  `setup_test_cache` delete it. Leftovers are bounded by the timeouts of one run.
- Stricter than CI: I found no test that it makes pass or fail. A test relying on another
  shard's download would be order-dependent upstream, since shards are unordered actions;
  functions of one shard still share a copy. The open risk is time (H-3), not content.
- Two oracle runs, `root-suite-5f68157` inactive, `--jobs 4 --test-jobs 4 --memory-max 12G`:
  `audit-hb-repo-contents` (`//src/test/py/bazel:repo_contents_cache_test`, 12 pass, 1 skip,
  4 wrapper calls for 4 attempts) and `audit-hb-repo-cache`
  (`//src/test/shell/bazel:bazel_repository_cache_test`, 17 pass, 6 for 6). Function names
  and statuses equal `oracle-9.3.2-run2`; every function came from XML.

**2. The deletion.** Two independent tests agree. The 701 kept entries were all born
2026-11-18 00:02:35 to 00:04:34, inside the `prepare` build (ended 00:07:47). The 1,479 deleted
were all born 00:23:38 to 02:27:45, during the baseline test runs; none is still present;
APPLE, BANANA and DEFERRED are gone. All 237 default targets are among the 242 targets
`prepare` builds, and the fixer's analysis of those needed no download. Six single-target runs
after the deletion passed (four of the fixer's, two of mine). A missing download in some other
target cannot be ruled out without a full run (C5).

**3. Log fallback.** Yes, with a constructed log: H-2. Not on any log on disk.

**4. `rerun-unmeasured`.** Kept out everywhere: `harness-b-watchfs` has no rerun name in
`results` or `functions`, the target counter is unchanged, and `compare` prints the rerun on
its own line. `summarize` and `scripts/ut-analysis` do not read `rerun`. The plan for
`blaze-8ecc520` (31 functions) equals, per shard, the functions the oracle's XML shows in that
shard minus those with a start line in Blaze's log (7, 21, 3). A function that started is never
planned, so one that ran and failed cannot be rerun. See H-5 for repeated reruns.

**5. The reparse.** Recomputed from the backups, and reproduced by my own reparse of copies.

| label | before | after | moved, all `None` to `fail` (log) |
| --- | --- | --- | --- |
| `blaze-8ecc520` | 2,715 / 151 / 12 | 2,715 / 153 / 10 | `build_without_the_bytes_test#test_downloads_minimal_bep_partially_failed_aspect`, `watchfs_test#test_command`, and `build_event_stream_test#test_glob_filesystem_operation_cost` |
| `blaze-8ecc520-daemon` | 2,779 / 48 / 51 | 2,779 / 49 / 50 | the same without `watchfs_test#test_command` |

Figures are retained / lost / absent. The `build_event_stream_test` name is on the baseline's
flaky list, so it is in neither figure. Targets and every other function record are identical.

**6. The baseline.** See the next section.

**7. Memory note.** It reads the counters before the job starts and after it ends, outside the
unit, so it does not affect the run. The subtraction is right (checked against the cgroup). Its
meaning for `max` and `oom_kill` is weaker than it reads: H-4.

**8. Batch A items for the next full runs.**

- A-4 (completeness is the BEP's last message only): matters. An interrupted oracle run would
  shrink the pass list; C3 requires `outer_exit` 0 or 3.
- A-5 (scan holes for scripts that ignore the lock): matters little. An old script from
  another checkout would rebuild the shared cache and share the outer server.
- A-6 (a killed `run` leaves its unit): matters if root kills a run. The next run deletes the
  orphan's snapshot and rewrites the wrapper under it; check `systemctl --user list-units
  'run-*'` first.
- A-9 (editor on the script blocks runs, small defects): does not matter for counts.

## Conditions

- **C1.** Before the commit: `sha256sum` of the seven files equals the table, and
  `python3 -B scripts/upstream-tests/test_run.py` reports 30 passed.
- **C2.** For every label behind a figure or the baseline, this prints `[]`, or each name is
  listed in the score note with its log lines:
  `python3 -c 'import json,sys; d=json.load(open(sys.argv[1])); print([k for k,f in d["functions"].items() if f.get("source")=="log" and f["status"]=="pass"])' <results.json>`
- **C3.** For every such label, `runs` has one record with `complete` true, `outer_exit` 0 or
  3, `oom_kills` 0, `repo_cache.wrapper_errors` 0, `repo_cache.wrapper_calls` equal to
  `repo_cache.test_attempts`, and `scripts_sha256` equal to the committed files.
- **C4.** STATUS and README give the `8ecc520` figures as in answer 5 and say the lost and
  absent split changed by a reparse; rerun results are never added to a score.
- **C5.** After the first full run of each binary under isolation: list every target with a
  timeout, with shard durations beside the old baseline's, and grep the logs of names that
  passed before and fail now for download errors. Report them; do not fold them into "flaky".
- **C6.** The baseline conditions below.

## Question 6: conditions for the new baseline, and wording

1. **Harness.** The audited files, or the same with H-1 and H-2 fixed and re-checked. If they
   are fixed after the baseline is recorded, a reparse of the baseline labels with the new
   parser must change 0 names.
2. **Runs.** Three full suite-mode oracle runs, each `--fresh` into its own label
   (`oracle-9.3.2-iso-r1`, `-r2`, `-r3`), default selection (237), harness defaults, the oracle
   binary `2e14c55c…`. Each run meets C2 and C3 and has `high +0` and `oom_kill +0` in its
   memory note. A run that fails one of these is discarded and repeated whole; nothing is
   merged into a label.
3. **Flaky names.** The file's own rule, computed by `summarize` from the three runs only:
   pass in every run, flaky in some, fail in none. Nothing is carried over from the old flaky
   list (5 targets, 39 functions); `external_integration_test` must come out as passing or be
   explained. No name is marked flaky by hand.
4. **File.** `corpus/upstream-tests/oracle-9.3.2-v2.json`, with the scripts' sha256 and the
   cache mode recorded in it. `oracle-9.3.2.json` stays unchanged (sha256 `3d7892fc…`).
5. **Diff.** The commit lists every name that is in one pass list and not the other, with the
   cause for each name that left (C5). A name lost to isolation is listed in the new file, not
   silently dropped.
6. **Old Blaze labels.** They may not be scored against the new baseline. They ran with the
   shared, polluted cache: `external_integration_test` shards 1 and 15 hang in them through
   the harness, and passes that leaned on shared entries may not hold. Such a comparison is a
   diagnostic only and must be labelled "mixed cache regimes, not a score". Old labels stay
   comparable with the old baseline. To bridge, run the `8ecc520` binary once under the new
   harness in each mode and publish both pairs. No "gained" or "lost" claim crosses the switch
   except name by name.

**Wording root may use.**

- Before (figures up to `8ecc520`): "2,715 of 2,878 functions (one process per command) and
  2,779 of 2,878 (server mode; run disturbed, see the correction) that Bazel 9.3.2 passes on
  this host, baseline `oracle-9.3.2.json`. That baseline was recorded on 2026-11-18 with a
  tests' repository cache shared between targets and runs. It leaves out
  `external_integration_test` and 10 of its functions as flaky for that reason."
- After: "X of N functions and Y of T targets, baseline `oracle-9.3.2-v2.json` (three oracle
  runs on <date>, harness <commit>, a private repository cache per test action). The
  denominator and the cache regime changed, so this is not comparable with figures against
  `oracle-9.3.2.json`. The same binary `8ecc520` scores 2,715 of 2,878 under the old pair and
  B of N under the new one."
- Not to be used: a trend line or a percentage that mixes the two baselines, or "the baseline
  was corrected" without saying that the direction of the change for other targets is not
  known until the diff of item 5 exists.

# Re-check of rounds 2 and 3

Date 2026-12-02. Same role (regression auditor, Fable 5.2, read-only). Subject: the changes
since the hashes above, as the fixer's report describes them in "Round 2" and "Round 3". The
re-check cancelled on 2026-11-27 left no result; I read its scratch files and used two
(`diff_log.py`, `reparse.py`) on fresh copies. My scratch: `~/.cache/blaze/work/audit-harness-b2/r3/`.

## Verdict: PASS, with conditions F1 to F7

H-1 and H-2 are closed. One new S2 finding (H-6): the round-3 failure rule can record a failure
for a function that passed. It is not in any count today and can never make a pass, so it does
not block; F2 guards it. I recommend fixing it before the commit.

Bound to these files (equal to the round-3 table, unchanged from my first to my last read):

| file | sha256 |
| --- | --- |
| `scripts/upstream-tests/run` | `c8e3f16aa11931d41be6c0d9222e086a45801fe9de920042a97a0eef3903604f` |
| `scripts/upstream-tests/ut_common.py` | `b77317f479f53ca6b48919cf4ab822a8ecdc1cd564d024e917357543447596f5` |
| `scripts/upstream-tests/compare` | `49d00444a19c2684915e4a7603e404b7f8738ffaabd292658d16f3a66175090a` |
| `scripts/upstream-tests/summarize` | `9730bf262fcd3fc5cb051f08dad8649b8094c0b91a7724a676673725d0a29104` |
| `scripts/upstream-tests/prepare` | `0f70e7564fbe9eabd54849c37a2f3147a90e84ea1b1df58764055243787fa5ad` |
| `scripts/upstream-tests/test_run.py` | `8e349dce48f021962a03630b7a8d7c134eda50019ed160e70b80433792c6affa` |
| `docs/upstream-tests.md` | `d3869ecb2158b72de9739aa92fccd4c7fee65d2f0a49f2248b6ec2dff46faa8c` |
| `corpus/upstream-tests/README.md` | `040f72c9ff46cd54619c405dae0e7e4db2db92af7fda75a45d092ca2ce51e379` |
| `docs/reviews/2026-11-27-harness-batch-b.md` | `a0dd9a7845bd3380718381a489673f90e587819e6ff3a50316c27d735cbac15b` |

HEAD moved from `bdc0ea35` to `d13c0725` while I worked. `docs/upstream-tests.md` is already
committed with this hash (checkpoint 48, `0e909d42`); the other files are still uncommitted.

## Findings

### S1

None.

### S2

**H-6 (new, round 3). A failure from the log for a function that passed.** `run:358-371`
records `fail` for any `<fn> FAILED[: ]` line in the function's own segment, and that wins over
the framework's `PASSED` line. Three ways, all only when the XML has no record of the function:

- The pattern also matches unittest.bash's ERR-trap line, `<fn> FAILED: terminated because this
  command returned a non-zero status:`. Twelve functions that the oracle passes print it in a
  tolerated subshell in every run, then get their `PASSED` line (for example
  `bazel_thinlto_test#test_bazel_thinlto`, `bazel_layering_check_test` both functions, six in
  `bazel_coverage_cc_*`; `diff_log.py` on `oracle-9.3.2` and `-run2`: 12 each). With the XML
  of the real `oracle-9.3.2-run2` shard removed, `shard_results` gives `fail (log)` for them.
- SIGTERM between a function's `PASSED` line and the next start line: `__test_terminated`
  prints the old `TEST_name`, and the function is failed with cause `timeout` (constructed
  log 11).
- `fail()` in a tolerated subshell, then `PASSED` (constructed log 13; none in the logs I read).

What wins: the XML record, if the unfinished XML has the name (checked); otherwise the log's
failure. Reach today: none. The 21 log-sourced failures in the four reparsed copies have no
`PASSED` line of their own, and every moved name was running when it was killed. Direction:
for Blaze it turns absent into lost (retained unchanged); for the oracle it could take a name
out of a pass list, which the diff of step 6 below would show. Fix: an own-segment `<fn>
FAILED:` line records a failure only when the segment holds no framework `PASSED` line for
that function; otherwise the function stays unmeasured, as in round 2. Add logs 11 to 13 to
`test_run.py`. The doc's "it was running when the timeout killed the shard" is true only
with that fix.

**H-2, what is left (masked, guarded by C2).** The four logs of the first audit are closed. A
pass can still be made when a hanging function's output holds a nested unittest.bash run of
the function that is next in the shard's order, and that function never starts: inside a dump
that a dashes line of the dumped log ends early (log 09), outside a dump (log 10), and for
absltest (log 18). No test at the pin does this: only `unittest_test.py` runs unittest.bash
inside a test, with other names, and no log of `oracle-9.3.2-run2` (432 shards) has two start
lines of one name. `compare check` lists every log pass with its lines.

### S3

None new. H-3 (cost of isolation on a full run) is still not measured.

### S4

- When an untrapped test dies of SIGTERM, bash prints `Terminated "$exe" "$@"` into test.log
  (not there without the wrapper). The test cannot see it; it can only prevent a log pass.
- `summarize` does not itself refuse a label with two run records or a `--test-timeout` run
  (tried); only `compare check` does. F4 makes the check mandatory.
- `scripts_sha256` covers `run` and `ut_common.py` only, not `summarize`, `compare` or
  `categories.py` (its `VACUOUS` list and `FLAKY_DOC` texts go into the baseline file).
- `finish_test_cache`'s `copyfile` and `memory_note_end`'s write still sit in `finally` and
  can raise on a full disk, before results.json is written.
- The fixer's report says `harness-b-ro-oracle` ran with the final files. Its record has
  `ut_common.py` `143de87d…`, not `b77317f4…`. The wrapper text was the same (I regenerated
  it for that stamp: `8a0b3fe8…`, equal to the recorded `wrapper_sha256`).
- `/home` has 90 GB free, below the 150 GB mark. `locks/label-tests-1.holder.json` is a stale
  record from 2026-11-19 (information only).

## Answers and evidence

**1. H-1: closed.** Pinned `test-setup.sh`, direct and through the final wrapper, SIGTERM sent
to test-setup.sh (`r3/h1/h1.py`, `k2.py`):

| test | direct | through the wrapper |
| --- | --- | --- |
| traps TERM, handler needs 2 s, exits 7 | handler done, marker, exit 7, 2.0 s | the same; `actions/` empty |
| no trap | dies at once | the same, plus bash's `Terminated` line; `actions/` empty |
| ignores TERM, exits 5 after 3 s | `survived`, exit 5 | the same; `actions/` empty |
| handler exits 0 | exit 0 | the same |
| signal masks seen by the test | `SigIgn 0`, `SigBlk 0` | the same |
| ignores TERM; SIGKILL to the groups after 1.5 s | test dead | test and wrapper dead, one copy left |

The wrapper cannot outlive or hide a kill: it stays in the child's process group, traps only
TERM, INT, HUP and QUIT, and the trap body is `:`. The copy a SIGKILL leaves is deleted at
the run's end. My oracle run with the final hashes, `audit-hb2-repo-cache`
(`bazel_repository_cache_test`, `root-suite-5f68157` inactive): 17 pass, all from XML, equal
to `oracle-9.3.2-run2`; 6 wrapper calls for 6 attempts, 0 errors, 0 left; `high +0`,
`oom_kill +0`; afterwards no copy, no server, 701 entries in the outer cache.

**2. H-2: closed for the four logs; see "what is left" and H-6.** Unit tests: 61 passed. Twenty
constructed logs (`r3/attack.py`, `r3/logs/`). As intended: pass printed in own output then
real `FAILED` is fail; nested run in a closed dump gives only the outer failure; trailing
output, an uncoloured `PASSED`, a wrong order and a name cut by `__pad` give nothing; a
finished XML takes nothing from the log. The timeout rule as ruled: the running function is
`fail`, source `log`, cause `timeout`; the next function has no record; the line inside a
dump records nothing; a terminated line after the summary line (real case:
`harness-b-timeout-oracle` shard 3) records nothing. `diff_log.py` (log alone against every
finished XML, four labels, about 2,800 functions each): 0 false passes.

**3. Reparse: confirmed** on fresh reflink copies (`r3/results/`, `r3/reparse.py`).

| label | before | after | names moved, all `None` to `fail` (log, timeout) |
| --- | --- | --- | --- |
| `blaze-8ecc520` | 2,715 / 153 / 10 | 2,715 / 153 / 10 | 2, both on the flaky list |
| `blaze-8ecc520-daemon` | 2,779 / 49 / 50 | 2,779 / 57 / 42 | 10: the same 2, and 8 in the pass list |
| `oracle-9.3.2`, `oracle-9.3.2-run2` | | | 2 each (the deferred-download functions) |

No target status and no pass set changes in any of the four. The names equal the fixer's
table. Root's own labels are not reparsed yet: they still give 49 / 50 in server mode.

**4. One line each.** None changes what a test can observe.

- H-5: closed. The first attempt's status is kept, all attempts are listed, `compare` counts
  functions rerun more than once.
- `--fresh` order: closed. `setup_test_cache` runs before the old results are deleted.
- Cleanup: closed for the reported case (`check=False`, `cleanup_failed`); see S4 for the rest.
- H-4: closed. Both deltas are stored; the line names `high` as the signal.
- Read-only `prepared`: closed. All 1,627 entries of the outer cache are 755 or 644, which is
  what `--no-preserve=mode` gives a copy, so a copy looks as before.
- Durable results.json: closed by reading (write, flush, fsync, rename, fsync of the
  directory); not testable without a crash.

**5. `compare check` and `summarize`: as stated** (`r3/fake.py`, fake labels).

- `check`: three good labels pass with `--baseline`. Each of these fails alone: two run
  records, `complete` false or missing, `outer_exit` 1 or 8, an OOM kill, `--test-timeout`,
  shared cache, a wrapper error, wrapper calls below or above the attempts, another or no
  script hash, a log pass. `--baseline` also fails on `high +5`, `oom_kill +1` or no note,
  and accepts `max +7`. A log-sourced failure is not looked at (F2).
- `summarize` on three labels: the name passing in two is flaky, the always-failing name and
  target are in neither list, an earlier `flaky` key is not carried over, `harness` holds
  each run's script hashes and cache mode. Refused: mixed hashes, mixed cache modes, an
  incomplete run, a partial run, another binary.

## Final conditions for root

- **F1. Before the commit.** `sha256sum` equals the table above (`docs/upstream-tests.md`
  already does at HEAD) and `python3 -B scripts/upstream-tests/test_run.py` reports 61
  passed. `test_run.py` is in the commit.
- **F2. H-6.** Either fix it first (then the same role re-checks that diff only, and a reparse
  of the four labels must give the names of answer 3), or commit as is and, for every label
  behind a figure or the baseline, this must print `[]`:
  `python3 -c 'import json,os,sys; p=sys.argv[1]; d=json.load(open(p)); print([k for k,f in d["functions"].items() if f.get("source")=="log" and f["status"]=="fail" and ("\x1b[0;32mPASSED\x1b[0m: "+k.split("#")[1]+"\n").encode() in open(os.path.join(os.path.dirname(p),f["log"]),"rb").read()])' <results.json>`
  A name it prints is unmeasured, not failed. If H-6 is fixed after the baseline, a reparse
  of the baseline labels must change 0 names.
- **F3. The `8ecc520` figures.** Reparse root's two labels with the committed parser, then
  publish 2,715 / 153 / 10 and 2,779 / 57 / 42, and say the lost and absent split changed by
  two reparses. C4 otherwise stands.
- **F4. The baseline, in this order.**
  1. Commit. No unit `run-*` left by a killed run, `root-suite-5f68157` inactive, disk
     cleaned (`scripts/clean-target`).
  2. Three full oracle runs, one after another, defaults, 237 targets:
     `scripts/upstream-tests/run --binary <oracle> --label oracle-9.3.2-iso-rN --fresh`.
  3. After each: `compare check --baseline oracle-9.3.2-iso-rN` exits 0, the line of F2
     prints `[]`, and the C5 list is written (every timeout with shard durations beside the
     old baseline's). A run that fails is discarded and repeated whole.
  4. `summarize oracle-9.3.2-iso-r1 oracle-9.3.2-iso-r2 oracle-9.3.2-iso-r3 --out
     corpus/upstream-tests/oracle-9.3.2-v2.json`. Read its `flaky.why`: the texts are from
     2026-11-18 and may not fit.
  5. `oracle-9.3.2.json` stays unchanged.
  6. The diff of the two pass lists, with a cause for each name that left.
  7. The bridge: the `8ecc520` binary once per mode under the new harness, each passing
     `compare check` (without `--baseline`; report its memory line) and F2. Publish both
     pairs.
  8. Then the newest checkpoint's runs, against v2 only.
- **F5.** C2, C3 (now `compare check`), C5 and question 6 items 3 to 6 stand as written.
- **F6. What the two rounds change in my answer to question 6.**
  - Item 1: H-1 and H-2 are fixed; the harness of the baseline is the table above.
  - Item 2: the checks are `compare check --baseline`, plus the line of F2.
  - A function killed by a timeout is now `fail`, not missing. `summarize` treats both as
    not passing, so no list changes, but old and new labels differ in the lost and absent
    split for this reason alone. Compare that split only between labels parsed by the same
    parser.
  - The "before" wording keeps its figures (2,715 and 2,779 of 2,878).
- **F7.** `scripts_sha256` in the baseline file names `run` and `ut_common.py`. The commit
  message of the baseline also names the commit of `summarize` and `categories.py`.

# Re-check of the H-6 fix

Date 2026-12-02. Same role (regression auditor, Fable 5.2, read-only). Subject: root's fix of
H-6 in `scripts/upstream-tests/run` and `scripts/upstream-tests/test_run.py`, nothing else.
Scratch: `~/.cache/blaze/work/audit-harness-b2/r4/`. No oracle or Blaze run was made.

## Verdict: PASS

H-6 is closed. No new finding above S4. Conditions F1 to F7 stand with the changes listed
below. Bound to these files (HEAD was `74eeb219`; all but `docs/upstream-tests.md` are
uncommitted):

| file | sha256 |
| --- | --- |
| `scripts/upstream-tests/run` | `a68ef7909eccbcc9d6c0e16d5688ec06c5c33da42b666fa5dffe1a6eba5edd3d` |
| `scripts/upstream-tests/ut_common.py` | `b77317f479f53ca6b48919cf4ab822a8ecdc1cd564d024e917357543447596f5` |
| `scripts/upstream-tests/compare` | `49d00444a19c2684915e4a7603e404b7f8738ffaabd292658d16f3a66175090a` |
| `scripts/upstream-tests/summarize` | `9730bf262fcd3fc5cb051f08dad8649b8094c0b91a7724a676673725d0a29104` |
| `scripts/upstream-tests/prepare` | `0f70e7564fbe9eabd54849c37a2f3147a90e84ea1b1df58764055243787fa5ad` |
| `scripts/upstream-tests/test_run.py` | `c65091977676eb04dee628be4b3d76e98c4c4fbec67e8499638f8e7febf3160b` |
| `docs/upstream-tests.md` | `d3869ecb2158b72de9739aa92fccd4c7fee65d2f0a49f2248b6ec2dff46faa8c` |
| `corpus/upstream-tests/README.md` | `040f72c9ff46cd54619c405dae0e7e4db2db92af7fda75a45d092ca2ce51e379` |
| `docs/reviews/2026-11-27-harness-batch-b.md` | `a0dd9a7845bd3380718381a489673f90e587819e6ff3a50316c27d735cbac15b` |

The seven other files have the hashes of the round-3 table.

## Answers and evidence

**1. The diff does only that: confirmed against the audited bytes.** I had kept no copy, but
the T3 checkpoint refs (`refs/t3/orchestration-v2/checkpoints/…`) hold both audited files:
blob `6058d9ee` is `run` with sha256 `c8e3f16a…`, blob `552627bf` is `test_run.py` with
`8e349dce…` (copies in `r4/before/`). `diff -u` against the working tree:

- `run`: two hunks, both in `parse_log`. Three docstring lines added; in the own-segment
  loop, a new `passed` (any raw line of the segment, dumps included, that matches
  `LOG_SH_PASS` for the function) and `and not passed` on the condition that records the
  failure. Nothing else in the file differs.
- `test_run.py`: one hunk. `test_terminated_or_fail_message_makes_a_failure` is replaced by
  `test_fail_message_with_the_framework_passed_line_is_unmeasured`,
  `test_signal_after_the_passed_line_is_unmeasured` and
  `test_fail_message_without_passed_line_stays_a_failure`.

**2. H-6: closed.**

- The real `oracle-9.3.2-run2` shards with the XML removed (`r4/aud/h6.py`):
  `bazel_thinlto_test#test_bazel_thinlto` and `bazel_layering_check_test` now give `{}`
  (before: `fail (log)`); with the XML, `pass (xml)` as before.
- Constructed logs (`r4/attack.py`): 11 (SIGTERM after `PASSED`) gives nothing; 12 (ERR-trap
  line, then `PASSED`) gives nothing for `test_a` and the pass of `test_b`; 13 (`fail()` in a
  tolerated subshell, then `PASSED`) gives nothing. The other 17 give what the round-3
  section describes.
- `diff_log.py` on the four labels (log alone against every finished XML): 0 false passes
  and now 0 false failures (round 3: 12 on each oracle label).
- It cannot make a pass. `passed` only removes a failure record; the veto set is built before
  it and without it, so a function with any `<fn> FAILED` line still never passes (cases 11
  to 13, 25, 30, 31 of `r4/h6b.py`: no pass in any).
- The result line still wins. A coloured `PASSED: <fn>` of the same name inside a dump, a
  real `fail()` line, then `FAILED: <fn>` (coloured or not): `fail` (cases 21, 22), because
  the new code runs only for names that have no result-line failure.
- What it can hide (cases 23 to 25): a function whose own segment holds a coloured `PASSED`
  line of its own name that the framework did not print (inside a dump, or echoed), and that
  is then killed before its result line. It becomes unmeasured instead of failed. I accept
  this: it is never a pass, `summarize` treats unmeasured and failed alike, only the lost and
  absent split of `compare` moves, and it needs a nested unittest.bash run of the same
  function name, which no test at the pin does (H-2, "what is left"). None of the 21
  log-sourced failures of the four labels has such a line.
- Unchanged where it should be: a `PASSED` line of the function in another segment, an
  uncoloured `PASSED`, or the `PASSED` of another function in the segment does not remove the
  failure (cases 26, 27, 29); a later function killed by the timeout is still `fail`,
  `timeout` (case 28).

**3. Reparse: the names and figures of answer 3** (`r4/orig/`, fresh copies of the four
labels from `~/.cache/blaze/upstream-test-results/`, new parser).

| label | before | after | names moved, all `None` to `fail` (log, timeout) |
| --- | --- | --- | --- |
| `blaze-8ecc520` | 2,715 / 153 / 10 | 2,715 / 153 / 10 | the same 2 |
| `blaze-8ecc520-daemon` | 2,779 / 49 / 50 | 2,779 / 57 / 42 | the same 10 |
| `oracle-9.3.2`, `oracle-9.3.2-run2` | | | the same 2 each |

No target status and no pass set changes. Second check (`r4/aud/`): copies of the round-3
results, which the audited parser wrote, reparsed with the new parser: `functions` and
`targets` of all four `results.json` are equal to the round-3 ones; only the `reparsed` stamp
differs.

**4. Unit tests.** `python3 -B scripts/upstream-tests/test_run.py`: 63 passed, 0 failed
(63 test methods in the file).

### S4

- `docs/upstream-tests.md` (line 412) and the fixer's report describe the failure rule
  without the new exception. The sentence is true now; one more sentence on "with its
  `PASSED` line: unmeasured" would complete it. Not a condition.

## Conditions that change

- **F1.** The table is the one above; the test count is 63.
- **F2.** Its first branch is done. The one-line check is no longer a condition: with this
  parser it can only print `[]` for a label parsed or reparsed by it. It stays useful on a
  label parsed by the round-3 parser (`c8e3f16a…`); such a label is reparsed before use
  anyway (F3). F4 step 3 and step 7 drop "the line of F2".
- **F6, item 2.** The checks are `compare check --baseline` alone.
- F3, F4 (otherwise), F5, F7 and the rest of F6 are unchanged. `scripts_sha256` of the
  baseline must name `run` `a68ef790…`.
