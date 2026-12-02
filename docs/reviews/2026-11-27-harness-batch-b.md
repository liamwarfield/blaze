# Harness batch B: upstream-test harness fixes (implementer's report)

Date 2026-11-27. Implementer (Opus 5.5). Tree: HEAD `8e10c3af` plus the uncommitted files below
(HEAD moved during the work: `8e10c3af`, `e3049c66`, `fab5e84a`, then `8e10c3af` again).
Paths edited (named by the task): `scripts/upstream-tests/` and `docs/upstream-tests.md`
(sections "Method" and "Harness problems"). `scripts/ut-analysis/` is unchanged. No Rust, no
Cargo, no git index command. The oracle baseline `corpus/upstream-tests/oracle-9.3.2.json` is
not edited.

## Files root should commit (sha256 of the working tree)

| file | sha256 |
| --- | --- |
| `scripts/upstream-tests/run` | `0fcf05b7ff0fb1e2fb4655b18ab26460f9ac10c6f134fa16a3ea6eff0b217dc4` |
| `scripts/upstream-tests/ut_common.py` | `2c8bd515434315ae944b30c0d575bedc8587ad2e993eaa834aab99600ae9960c` |
| `scripts/upstream-tests/prepare` | `0f70e7564fbe9eabd54849c37a2f3147a90e84ea1b1df58764055243787fa5ad` |
| `scripts/upstream-tests/compare` | `96973419fdc00d75341c470024358cdfe54e67ab62802e453a7ab3ad54bda3b1` |
| `scripts/upstream-tests/test_run.py` (new) | `01a80994be42af4bc66c06f4baab26e223c9bbbc2247452e0f67f03de6219f5b` |
| `docs/upstream-tests.md` | `a68b156be92de06b18f530de6f7de6faef716f2ad4cbe120324404a2f0828ba6` |
| this report | (as committed) |

Nothing here is committed at HEAD `8e10c3af`. For a while root's checkpoint `e3049c66`
(later no longer on `main`) held `docs/upstream-tests.md` with my batch-B sections. The
correction note near the top of that file (the block added after line 112, "Correction,
2026-11-27 03:00") is root's uncommitted text, not mine. The sha256 above covers the whole file.

Note for root: three runs of another agent (`skymeld-pyzip-1`, `-2`, `-3`, 03:08-03:12) took
the outer lock between mine and so ran with these uncommitted scripts from the tree.

## Item 1: repository cache isolation

**Upstream.** `.bazelrc:78-82` (config `ci-linux`): the outer build's
`--repository_cache=/var/lib/buildkite-agent/bazeltest/repo_cache`, the same path as
`--test_env=REPOSITORY_CACHE`, and `--sandbox_writable_path=/var/lib/buildkite-agent/bazeltest`.
`src/test/shell/testenv.sh:331-342` and `src/test/py/bazel/test_base.py:94-104` write
`common --repository_cache=$REPOSITORY_CACHE` into the inner bazelrc. So on CI the tests start
from the downloads of the outer build (the build plus `//src:test_repos`) and write into the
same directory, shared by all targets of one CI job. The pinned source does not say how long
that directory lives on a CI agent; I assume one job.

**What was wrong here.** Up to 2026-11-18 ~02:30, tests wrote straight into the outer cache
`~/.cache/blaze/upstream-tests/repo-cache`. Since then they had a shared, writable
`test-repo-cache` (hardlinks of the outer cache) kept across runs. Both outlived runs.

**Entries written by earlier runs (measured, then removed).** `prepare clean-cache` (new)
analyses the targets `prepare` builds (`build --nobuild --keep_going`, 242 targets) with the
oracle in a fresh output root over a reflink copy of the outer cache whose files are dated
1970. Bazel touches an entry on every hit (`DownloadCache.java:214`, `:252`), so the entries
still dated 1970 were not used. Result (45 s, exit 0, 0 downloads missing):

- outer cache: 2,180 entries; 701 used; **1,479 not used**. The 701 used are exactly the
  entries born during `prepare` (2026-11-18 00:02-00:04; the prepare build ended 00:07:47).
  The 1,479 were born 2026-11-18 00:23:38 to 02:27:45, during the baseline runs; 7,369,399,266
  bytes. They include APPLE `3d563c5d…`, BANANA `b96a1e6b…` (born 00:49:57, during
  `oracle-9.3.2-v0a`) and DEFERRED `e55e914f…` (00:51:40).
- old `test-repo-cache`: 8,662 entries (12 GB apparent), 2,180 of them hardlinks of the outer
  cache, **6,482 written by tests**; plus `contents/` (repo contents cache, 1.3 GB).
- Deleted with `prepare clean-cache --apply` (03:07:32): the 1,479 outer entries and the whole
  `test-repo-cache`. The list with sha256, birth time and size of each:
  `~/.cache/blaze/upstream-tests/clean-cache-20261127T030603.txt` (copy in
  `~/.cache/blaze/work/harness-b/`); the old test cache's entry list:
  `~/.cache/blaze/work/harness-b/test-repo-cache-entries.txt`. The outer cache now has 701
  entries (3.2 GB).

**Choice: a private reflink copy per test action.** Every test runs through
`--run_under=~/.cache/blaze/upstream-tests/run-under/repository-cache`
(`ut_common.py:262` `RUN_UNDER_SCRIPT`, `:320` `setup_test_cache`, `:350`
`test_cache_flags`; doc at `:236` `TEST_CACHE_DOC`). Under the outer lock each run takes a
reflink snapshot of the outer cache's `content_addressable` (`test-repo-caches/<stamp>/
prepared`). The wrapper makes `actions/<random>/content_addressable` as a reflink copy of that
snapshot, sets `REPOSITORY_CACHE` to it, and runs the test as `test-setup.sh` would: same
absolute path (`$TEST_SRCDIR/$TEST_WORKSPACE/<runfiles path>`, test-setup.sh's `rlocation`),
same arguments, same environment otherwise. Then it deletes the copy. The repo contents cache
starts empty in every copy, as before. A command `--run_under` with a `/` needs no shell
(`TestTargetExecutionSettings.java:167`); the test's `$0` and exit code are unchanged. The run
deletes `test-repo-caches/<stamp>` at its end (copies of killed tests included), and the next
run deletes leftovers. Each wrapper call logs one line, and `run` checks the count against the
BEP's test attempts (`run:700` `print_test_cache_note`). A wrapper failure prints
`REPO_CACHE_WRAPPER_ERROR` and fails that test; `run` counts such logs. A file system without
reflinks refuses the run (no silent hardlink fallback).

Why this one:
- Reflinks give each action its own inodes, so no test can change the prepared set's content,
  mode or mtime. Hardlinks would share inodes, and a test that ran `chmod -R u+w` on its cache
  could then make a later in-place write reach the prepared files.
- Per action rather than per target, because a per-target copy cannot be deleted while
  concurrent shards use it. Kept until the run ends, 237 targets' repo contents caches would
  need tens of GB.
- Restoring one shared cache at the start of each run would still let one target's downloads
  reach later targets of the same run. The task rules that out.

Cost. Disk: 0 bytes of data per copy (`btrfs filesystem du`: 0.00B exclusive for a full
copy); metadata only. Each copy and its repo contents cache are deleted when the test returns,
so the peak is the tests running at once (6 by default). Time: 0.05 s per copy of 701 entries
(warm, measured 3 times; 0.99 s once, cold). A one-time re-analysis of the outer, because
`--run_under` is part of the configuration (`external_integration_test`: 313 packages, no
rebuild). Indirect cost: a test no longer finds repos that earlier targets extracted into a
shared repo contents cache, and no longer finds downloads that earlier targets made. This is
stricter than CI, where shards and targets of one job share. Measured on
`external_integration_test` shards 2-14 (sum of durations; shards 1 and 15 hung before):

| run | cache | sum shards 2-14 | shard 1 | shard 15 |
| --- | --- | --- | --- | --- |
| `blaze-8ecc520-daemon` (root, full run) | shared, old | 337.7 s | 900 (timeout) | 900 (timeout) |
| `harness-b-ext` run 1 | per action | 397.0 s | 30.1 | 21.2 |
| `harness-b-ext` run 2 | per action | 359.7 s | 27.6 | 20.6 |
| `oracle-9.3.2-run2` (baseline) | shared, old | 289.6 s | 900 (timeout) | 900 (timeout) |
| `harness-b-ext-oracle` | per action | 406.6 s | 39.0 | 29.6 |

The machine load differs between these runs: 5 and 3 other jobs were in the jobs slice at the
start of mine. So the 6-40 % rise cannot be split between load and the colder caches. It has to
be measured on a full run.

**Verified.**
- `harness-b-ext` (`//src/test/shell/bazel:external_integration_test`, server-mode wrapper
  `…/ut-bin/238f2559…/blaze-daemon`, sha256 `1facc408…`, made by `scripts/server/ut-wrapper
  make ~/.cache/blaze/work/root-runs/blaze-8ecc520`), twice in a row (stamps
  `20261127T030745` and `20261127T031202`): target pass, 76 of 76 functions pass both times.
  `test_deferred_download_smoke` (shard 15), `_two_parallel_downloads` (shard 1), `_error` and
  `_unwaited` pass both times. 15 wrapper calls for 15 attempts, 0 copies left behind.
- `harness-b-ext-oracle` (oracle binary, `20261127T031415`): target pass, 76 of 76, the four
  deferred-download functions pass.
- After all runs the outer cache still has 701 entries and no APPLE entry.
- `harness-b-py-oracle` (`//src/test/py/bazel:bazel_fetch_test`, oracle): 12 of 12 pass, as in
  the baseline; 5 wrapper calls for 5 attempts. This checks the wrapper with a py_test.
- Why the baseline lacks this target: `oracle-9.3.2-v0a` (00:29, clean cache) passed it and
  wrote APPLE and BANANA at 00:49:57. `oracle-9.3.2-v0b`, `oracle-9.3.2` and
  `oracle-9.3.2-run2` timed out on shards 1 and 15. So the baseline counts the target and the
  functions of those shards as flaky or not passing (66 of its 76 functions are in the pass
  list).

## Item 2: build failures as `build_fail`

This was already fixed in audit-3 batch A (2026-11-19; `run:379` reads `failureDetail` without
`success: false` as a build failure, `compare` counts its functions as lost). The doc's harness
problem 1 was stale. I added tests (`BepTest`: `collect` gives `build_fail`, and `compare` counts
the target and its function as lost). Neither `8ecc520` label has a build failure, so the
reparse moves no target from absent to lost (the task expected some).

## Item 3: functions missing from test.xml

`run:340` `shard_results`: the XML's test cases (parsed directly or after removing the
characters XML 1.0 forbids, as before), plus every function the shard's test.log reports and
the XML lacks, with `"source": "log"`. `run:277` `parse_log`: a result line counts only after the
framework's own start line for the same name, with no other start line in between
(unittest.bash `** <fn> ****` then `PASSED|FAILED: <fn>`; absltest `[ RUN ] <C.t>` then
`[ OK ]|[ FAILED ]|[ SKIPPED ]`). Only names the target's sources define count
(`source_functions`; 2,877 of the 2,878 oracle-passing names are found that way), and a FAILED
line wins. This also fixes audit-3 A-7 (last line won; any name accepted). Shards with a log and
no XML are read too (`run:431`). The fallback now also covers XML that parses but lacks
functions: unittest.bash's writer overflowing on the failing function, and a shard killed by
its timeout (the functions that finished before it). A function hanging when the timeout kills
it has no result line (unittest.bash prints `<fn> FAILED: terminated by signal TERM`, which
does not count), so it stays absent, not lost.

`reparse` now keeps the previous file as `results.json.before-reparse-<time>` and appends a
`"reparsed"` record (time, names changed, scripts' sha256). This is audit-3 A-8.

**Reparse of the two labels (root's runs; compare against `oracle-9.3.2.json`):**

| label | before (functions) | after | names changed | why |
| --- | --- | --- | --- | --- |
| `blaze-8ecc520` | retained 2,715, lost 151, absent 12 | retained 2,715, lost 153, absent 10 | 3 (`None` to `fail`, source `log`) | writer overflow on the failing function: `build_without_the_bytes_test#test_downloads_minimal_bep_partially_failed_aspect` (shard 5), `watchfs_test#test_command`, `build_event_stream_test#test_glob_filesystem_operation_cost` (shard 1; not in the oracle pass list, so not in the compare figures) |
| `blaze-8ecc520-daemon` | retained 2,779, lost 48, absent 51 | retained 2,779, lost 49, absent 50 | 2 (same, without watchfs) | as above |

Targets: unchanged in both (185/52 and 207/23/7). Nothing else changed. No function came from
a timed-out shard's log in these labels: the timed-out shards' finished functions were already
in their XML, and the hanging function has no result line. Backups:
`results.json.before-reparse-20261127T030439` in both label directories (written by this
reparse).

## Item 4: rerun of functions an XML writer overflow left unmeasured

`run rerun-unmeasured --label <suite label> --binary <same binary> [--target GLOB] [--dry-run]`
(`run:846` `rerun_main`, `run:906` `locked_rerun`, help at `run:827`).

`unmeasured_functions` (`run:765`) finds shards whose log has `unittest.bash: line N: …perl:
Argument list too long`. It computes the shard's functions as unittest.bash does: the
`test_*` functions in `declare -F` order (sorted), dealt with awk `NR % N == INDEX`. It checks
that the log's start lines are exactly the first functions of that list, in order; otherwise
it skips the target with a note. It takes the rest of the list that has no result. Each such
function then runs as its own unmodified `bazel test --test_filter=<fn>
--test_sharding_strategy=disabled` (TESTBRIDGE_TEST_ONLY), in one outer job, as per-function
mode does, under the same locks and with the same repository-cache wrapper. Results go to
results.json `"rerun"` (`runs`, `targets`, `functions`), never into `"functions"` or
`"results"`. A later suite run of a target drops that target's rerun results (`run:806`).
`reparse` re-derives them. `compare` prints one extra line below the totals, in the wording of
the audit-3 ruling, and lists `RERUN` names (`compare:143`).

Plans at `8ecc520` (dry runs): suite label 31 functions (`build_without_the_bytes_test`
shard 5: 7, `build_event_stream_test` shard 1: 21, `watchfs_test`: 3); server-mode label 28.
Each computed shard matched its log.

End to end, on labels of my own: `harness-b-watchfs` (suite run of `watchfs_test`, binary
`root-runs/blaze-8ecc520`): `test_command` fail (source `log`), the target fail.
`rerun-unmeasured` ran the 3 others: 2 pass, `test_special_chars` fails. `compare` prints
`functions retained 0 lost 1 absent 2877` and, separately, "2 of the 3 absent functions that
were rerun pass". The suite figures did not change. A reparse kept the rerun section.

## Item 5: `--dry-run`

This was already fixed in batch A. I checked it again: `run --dry-run` and `run rerun-unmeasured --dry-run`
create no results directory and no lock file (unit test `DryRunTest` for `run`; by hand for
both). The dry run prints the new `--run_under` flag.

## Item 6: memory note

`run:717` `memory_note_start` writes `memory-slice-<stamp>.json` with the agents' slice
(`app-t3code-agents.slice`) `memory.events` at the start and the units populated in
`app-t3code-agents-jobs.slice` (unit, description, since, memory). It prints those units
before the run starts. `run:733` `memory_note_end` adds the end counters and the difference.
The final line prints `agents' slice memory.events high +H max +M oom_kill +K; N other units
in the jobs slice at start`. The run record keeps the summary (`slice_memory`) with the
repository-cache record (`repo_cache`) and the scripts' sha256 (part of audit-3 A-3). Seen:
`harness-b-ext` run 1: high +150, 5 units at the start (`blaze-keeper`, a remote worker, an
incremental fuzz job of 2.6 GB, a cargo test, a skymeld loop). Run 2: +0, 3 units.

## Tests

`python3 -B scripts/upstream-tests/test_run.py`: **30 passed, 0 failed, 0 skipped**. They cover
the log parser (start lines, allowed names, fail wins, nested output, absltest),
`shard_results` (XML only, XML over log, sanitized XML, unparsable XML, writer overflow,
timeout, log without XML, fail across shards), BEP build failure and compare, the shard
computation and its order check, compare's rerun line, `rerun_functions` and
`drop_rerun_targets`, the wrapper run as test-setup.sh runs it (private copy, unchanged
prepared file, exit code, `$0`, arguments, log line, failure marker), dry run, and the memory
text. They write only under `~/.cache/blaze/work/upstream-tests-unit` (removed at the end).

## Runs made (all focused, one target each, `--jobs`/`--test-jobs` defaults of the harness)

| label | binary | result |
| --- | --- | --- |
| `harness-b-ext` (2 runs) | server wrapper `1facc408…` | pass, 76/76, both |
| `harness-b-ext-oracle` | oracle | pass, 76/76 |
| `harness-b-watchfs` (+ rerun) | `blaze-8ecc520` `238f2559…` | fail; rerun 2/3 |
| `harness-b-py-oracle` | oracle | `bazel_fetch_test` pass, 12/12 |

Plus `prepare clean-cache` (one oracle server, fresh output root, deleted) and its `--apply`.
`root-suite-5f68157` was inactive before each. The outer lock queued my second run behind
another agent's three runs.

## Not verified

- No full suite run. The time cost of per-action isolation on a whole run, and its effect on
  targets other than `external_integration_test` and `bazel_fetch_test`, are not measured.
- The baseline was recorded with the 1,479 test-written entries in the outer cache and a
  shared tests' cache. Some oracle passes may have depended on them; that is not measured, for
  either binary. A fresh oracle baseline under this harness would settle it, and would also
  count `external_integration_test` (and its shards 1 and 15) as passing. Root decides.
- Filtered mode was not run with the wrapper. Per-function mode was only run through
  `rerun-unmeasured`, which uses the same `_inner` job.
- `rerun-unmeasured` handles only unittest.bash overflows; absltest has no such writer.

## Open problems

1. `corpus/upstream-tests/README.md` still describes the old shared tests' cache ("hardlinked,
   with an empty repo contents cache at the start of each run"). That file was not in my task.
2. The baseline question above (re-measure the oracle under the isolated cache).
3. Isolation is stricter than CI (no sharing between shards or targets of one run, the repo
   contents cache is never warm). If a full run shows timeouts that come from it, an
   alternative is one copy per target kept until the run ends, at the disk cost noted under
   item 1.
4. Audit-3 A-4, A-5, A-6 and A-9 are untouched.

## Round 2 (after the audit `docs/reviews/2026-11-27-audit-harness-b.md`, PASS with conditions)

Tree: HEAD `8e10c3af` plus the uncommitted files below. Paths: `scripts/upstream-tests/`,
`docs/upstream-tests.md` ("Method", "Harness problems"), and `corpus/upstream-tests/README.md`
(named by root for this round). No Rust, no Cargo, no git index command, no whole-suite run.

### H-1 (S2): the wrapper now outlives a timeout's SIGTERM

- `ut_common.py:275`: `trap : TERM INT HUP QUIT` at the top of the wrapper. While the test
  runs in the foreground, bash defers the trap. The test gets the signal itself (same process
  group, test-setup.sh `kill -TERM -<pgid>`), and its handler runs to the end. Then the
  wrapper deletes its copy and exits with the test's code. Trapped signals return to their
  defaults in the test.
- Docs no longer say "exactly as test-setup.sh would". `TEST_CACHE_DOC` (`ut_common.py:236`),
  `docs/upstream-tests.md` Method, and `corpus/upstream-tests/README.md` now say: the same path
  and arguments; the test is the wrapper's child, so its parent, group leader and `SHLVL`
  differ; the SIGTERM handling runs as without the wrapper. The copy time is now given as
  0.05 s warm.
- Test `TestSetupTimeoutTest` (`test_run.py:463`). It runs the pinned
  `tools/test/test-setup.sh` twice, once directly and once with the wrapper as the
  `--run_under` command. The test traps TERM and needs 2 s in its handler, and SIGTERM goes to
  test-setup.sh, as on a Bazel timeout. Both runs print `-- Test timed out`, `handler start`
  and `handler done`, write the marker, and exit 7. With the wrapper, `actions/` is empty
  afterwards. With the trap line removed from the wrapper, the same test fails (`handler
  start` only), which reproduces the audit's finding.
- Real run `harness-b-timeout-oracle` (oracle, `external_integration_test`, new diagnostic
  option `--test-timeout 20` → `--test_timeout=20`; test unmodified). 11 of 15 shards timed
  out. Every timed-out log I read (shards 8, 9, 11, 13, 14) has the `-- Test log:` dump and
  `<fn> FAILED: terminated by signal TERM.` from unittest.bash's `__test_terminated`. There
  were 15 wrapper calls for 15 attempts, `left_behind` 0, and `test-repo-caches/` is empty
  afterwards. `run:1186` adds the option and `run:1407` records it. `compare check` rejects a
  run that used it.

### H-2 (S2): the log fallback can no longer make a pass

`run:250-268` (patterns), `run:294` `parse_log`, `run:400` `parse_xml`, `run:425`
`shard_results`, `run:446` `shard_order`.

- The log is read only when the XML is not the framework's finished report: no `tests` count
  on every `<testsuite>`, or Bazel's stand-in (test cases that are not functions of the
  target). A finished report takes nothing from the log. This covers the audit's case 3 when
  the XML is intact.
- Shell. Outer start lines are `** <fn> ****` outside `-- Test log:` dumps (a dump runs to the
  next line of dashes). Every such line, of any name, ends the previous function's segment.
  The summary line `** N / M tests passed.` also ends one. The start lines of known functions
  must be exactly the first functions unittest.bash runs in that shard: sorted, kept by the
  invocation's `--test_filter`, dealt with `NR % N == INDEX`. If not, nothing passes.
- A pass needs exactly one raw, coloured `\e[0;32mPASSED\e[0m: <fn>` line in its own segment,
  outside dumps, after a blank line, with only blank or date lines after it in the segment.
  The name must have exactly one start line.
- A `FAILED: <fn>` line (coloured or not), anywhere including dumps, records a fail and wins
  over any PASSED. It counts only for a name that started in this log and belongs to this
  shard.
- `<fn> FAILED: …` lines (fail(), `terminated by signal`) veto a pass but record nothing alone,
  so a function the timeout killed stays unmeasured, as before. I chose this to keep the
  figures unchanged (item 5). Making `terminated` a fail would move the hung functions of
  timed-out shards from absent to lost: 2 names in `blaze-8ecc520`, 10 in the server-mode
  label. That is root's decision, not a parser fix.
- absltest: a segment is `[ RUN ] C.t` up to the next `[ RUN ]`, a line of dashes, or
  `Ran N tests`. `[ FAILED ] C.t` or `FAIL:/ERROR: t (…C.t)` anywhere is a fail. A pass (or
  skip) is exactly one `[ OK ] C.t` (`[ SKIPPED ]`) line in the segment, with only blank lines
  after it, for a name started once.
- Tests, in `ParseLogTest` and `ShardResultsTest` (`test_run.py:65`, `:197`). The audit's four
  constructed logs:
  1. A pass printed inside the function's output, then the real FAILED: fail.
  2. absltest `[ OK ]` then `[ FAILED ]`: fail.
  3. A nested `** test_b` plus PASSED, inside a dump and outside one: only `test_a` fail, and
     `test_b` never passes. A finished XML takes nothing from the log.
  4. An unknown inner start line in the dump: `test_a` fail.

  Further cases: an uncoloured PASSED, a PASSED followed by more output (killed), a PASSED
  with no blank line before it, the summary line ending the last segment, a terminated
  function alone, `terminated` and fail() vetoes, an order mismatch (no pass, fails kept), a
  FAILED of another shard's name, and Bazel's stand-in XML.

### Item 3 (S3, S4)

- **H-5.** A second `rerun-unmeasured` keeps every attempt (`run:1115`). `rerun_functions`
  (`run:940`) reports the first attempt's status and lists every attempt under `attempts`.
  `compare` counts functions rerun more than once on its rerun line (`compare:236`). Test
  `test_first_attempt_wins` covers this.
- **`--fresh`.** `run:1280`: the reflink snapshot (`setup_test_cache`, which refuses a file
  system without reflinks) is made before `--fresh` deletes the old results.
- **Cleanup in `finally`.** `_rmtree(check=False)` and `remove_test_caches(check=False)`
  (`ut_common.py:309`, `:316`). `finish_test_cache` (`run:785`) never raises. It records
  `cleanup_failed` and warns, and the next run deletes the directory. Test `CleanupTest`
  covers it.
- **H-4.** `slice_memory_events(local=True)` reads `memory.events.local`
  (`ut_common.py:378`). The note stores both deltas with a `meaning` text (`run:850`). The
  final line reads "agents' slice over MemoryHigh: high +H (slice itself +h); subtree incl.
  other units: max +M oom_kill +K" (`run:873`). Docs say that `high` is the signal.
- **README.** `corpus/upstream-tests/README.md` now describes the per-action cache, the
  cleanup and the old shared regime behind `oracle-9.3.2.json`, the new log rule, `compare
  check`, and the v2 baseline procedure. It also corrects "exactly as upstream's CI".
- **Not done.** Making the `prepared` snapshot read-only (audit S4 hardening): a plain `chmod`
  would make the copies' directories read-only too, and the wrapper would then need a mode
  fix-up per copy. Not in this round's list.

### Item 4: C2/C3 as a tool; `summarize` for the baseline

- `compare check <label|results.json> ... [--baseline]` (`compare:123`, help in USAGE).
  - C2: lists every function with source `log` and status `pass`, with the log lines naming
    it.
  - C3: exactly one run record; `complete` true; `outer_exit` 0 or 3; `oom_kills` 0; no
    `--test-timeout`; cache mode per action; `wrapper_errors` 0; `wrapper_calls` equal to
    `test_attempts`; `scripts_sha256` equal to `git show HEAD:scripts/upstream-tests/{run,
    ut_common.py}` (`compare:103`).
  - `--baseline` adds `high +0` and `oom_kill +0` from the memory note.
  - Exit 1 if any label fails. Tests in `CheckTest` (each C3 condition separately).
  - Run on my labels it reports C3 NOT MET: the scripts are not committed, and
    `harness-b-ext` has two runs. `blaze-8ecc520` fails C3 because it ran under the shared
    cache.
- **`summarize`, checked.** It already did what question 6 asks. Pass in every given run →
  `passing`; pass in some → `flaky`; pass in none → `failing`. It never reads results.json
  `flaky` (it only writes that key with `--mark-flaky`) and never reads `rerun`.
  `categories.py` contributes only explanatory text (`FLAKY_DOC`, failure categories) and the
  hand-made `VACUOUS` list, which takes vacuous targets out of `passing`.

  Changed (`summarize:109-116`, USAGE):
  - It records `harness` (per run: stamp, `scripts_sha256`, cache mode) in the file.
  - It refuses runs whose `scripts_sha256` or cache mode differ.
  - The `rule` text says "computed from these runs only".

  Root's command is `summarize oracle-9.3.2-iso-r1 oracle-9.3.2-iso-r2 oracle-9.3.2-iso-r3
  --out corpus/upstream-tests/oracle-9.3.2-v2.json`. `--out` is needed, because the default
  name is the first label. Not run for real. `SummarizeTest` runs it on fake labels:
  - an earlier `flaky` key is not carried over;
  - a target passing in two of three runs is flaky;
  - mixed regimes are refused.

  `FLAKY_DOC` still holds 2026-11-18 explanations keyed by target. If one of those targets is
  flaky again, its old text is printed as the reason. Root should check it.

### Item 5: verification

- `python3 -B scripts/upstream-tests/test_run.py`: **54 passed, 0 failed, 0 skipped** (30
  before).
- Reparse of reflink copies (in `~/.cache/blaze/work/harness-b/reparse2/`) of
  `blaze-8ecc520` and `blaze-8ecc520-daemon`, against their state after my first reparse:
  **0 names, 0 function records, 0 target records changed**. The log-sourced functions are
  the same 3 and 2 failures as before. A first attempt that counted `terminated` lines as
  failures changed 2 and 10 names; that is why `terminated` is now a veto only (see H-2).
- The same reparse of copies of `oracle-9.3.2` and `oracle-9.3.2-run2`: 0 names changed, no
  log pass (deleted afterwards).
- `harness-b-timeout-oracle` (see H-1). `harness-b-watchfs` reparsed with the new rerun logic:
  0 names changed, rerun statuses unchanged, `attempts` present.
- Dry runs write nothing (`harness-b-dry2` was not created).

### Files root should commit, round 2 (sha256 of the working tree)

| file | sha256 |
| --- | --- |
| `scripts/upstream-tests/run` | `b8e19f27d15dd65eb662b76c7ab16633064e0125e506ea0dd9057950226c9629` |
| `scripts/upstream-tests/ut_common.py` | `869ebe6345125c6260a123f99a39277315756d8e86e547127c76a851243c3394` |
| `scripts/upstream-tests/prepare` | `0f70e7564fbe9eabd54849c37a2f3147a90e84ea1b1df58764055243787fa5ad` (unchanged) |
| `scripts/upstream-tests/compare` | `49d00444a19c2684915e4a7603e404b7f8738ffaabd292658d16f3a66175090a` |
| `scripts/upstream-tests/summarize` | `9730bf262fcd3fc5cb051f08dad8649b8094c0b91a7724a676673725d0a29104` |
| `scripts/upstream-tests/test_run.py` (new) | `7f7dfe2d255cb95e75b7f97f7640587e0c59a28edb04dd66461085bf5534fdce` |
| `docs/upstream-tests.md` | `21517f458b242ae60a82eec608faf1078e7734c491ca24dba946b012413351b8` |
| `corpus/upstream-tests/README.md` | `d2084dce4bec7081f67a1051a34de91b6bfed69ad374ca79e2fd74a6e3f29c92` |
| this report | (as committed) |

`docs/upstream-tests.md` still contains root's uncommitted correction note (after line 112),
which is not mine. C3 compares a run's `scripts_sha256` (of `run` and `ut_common.py`) with
HEAD, so the new baseline runs should start after these files are committed.

### Open

1. Whether a function killed by a timeout (`terminated`) should count as lost rather than
   absent is root's decision. The parser can do it in one line (`run:349-355`); it would
   change the figures (2 and 10 names, see above).
2. The `prepared` snapshot is still writable by tests (S4 hardening, not done).
3. Audit-3 A-4, A-5, A-6 and A-9 are unchanged.
4. `FLAKY_DOC` text in `categories.py` may be stale for the v2 baseline.

## Round 3 (root's ruling on timed-out functions; read-only snapshot)

Tree: HEAD `8e10c3af` plus the uncommitted files below. The machine restarted twice during
this round (about 04:00, and again before 11:05). See "Restarts" for what that interrupted and
what I cleaned up.

### Timed-out functions (root's ruling)

- `run:309` (docstring) and `run:363-371`. A function's own segment (its outer start line up to
  the next start line or the summary) may hold unittest.bash's `<fn> FAILED: ...` line outside
  a `-- Test log:` dump. Then the function is recorded as failed with source `log`, and the
  line is kept as its message. `terminated by signal` gives `cause: "timeout"` in the function
  record (`run:569`). The same holds for a `fail()` line (no cause field).
- Functions of the shard that never started stay unmeasured. The same line inside a dump, or in
  another function's segment, records nothing but still forbids a pass for that name. A pass
  still needs everything round 2 requires.
- Unit tests (`test_run.py:160-205` and the round-2 cases changed to match):
  - a terminated function is a timeout failure, and the next function (never started) gets no
    record;
  - the cause reaches the function record through `shard_functions`;
  - a terminated line inside a nested dump records nothing, and the same holds for the
    function's own terminated line inside a dump;
  - a `fail()` line with no result line is a failure, and a `fail()` or terminated line in the
    function's own segment wins over a later PASSED;
  - a `fail()` line in another function's segment only forbids a pass for its name.

**Reparse of reflink copies with the final files** (list in
`~/.cache/blaze/work/harness-b/reparse5/names.txt`; it is identical to the list I made before
the restart). No target status changed, and no name moved into or out of a pass list. Every
moved name is `None` (absent) → `fail`, source `log`, cause `timeout`:

| label | names moved | the names |
| --- | --- | --- |
| `blaze-8ecc520` | 2 | `external_integration_test#test_deferred_download_smoke`, `#test_deferred_download_two_parallel_downloads` |
| `blaze-8ecc520-daemon` | 10 | the same two; `bazel_execute_testlog#test_execute_testlog`; `bazel_with_jdk_test#test_bazel_detects_local_jdk_version11`; `disk_cache_test#test_cache_hit_on_source_edit_after_test_failure`; `execroot_test#test_java_smoke_with_new_layouts`; `bazel_worker_multiplexer_test#test_build_fails_when_worker_returns_junk`, `#test_crashed_worker_causes_log_dump`, `#test_environment_is_clean`; `run_test#test_consistent_command_line_encoding` |
| `oracle-9.3.2` | 2 (root expected 0) | the two deferred-download functions |
| `oracle-9.3.2-run2` | 2 (root expected 0) | the two deferred-download functions |

- The oracle labels move 2 names each, not 0. Their shards 1 and 15 hung too, under the
  polluted cache. Both names are on the baseline's flaky list, so they leave no figure and the
  baseline file is not affected. A future `summarize` of those labels would still call them
  flaky, because they passed in `-v0a`.
- Compare against `oracle-9.3.2.json` (functions retained / lost / absent):
  - `blaze-8ecc520`: 2,715 / 153 / 10, unchanged. Its two names are on the flaky list.
  - `blaze-8ecc520-daemon`: 2,779 / 49 / 50 → 2,779 / 57 / 42. 8 of its 10 names are in the
    pass list, and they move from absent to lost.
- Root's labels themselves were not reparsed in this round, only copies.

### Read-only `prepared` snapshot: done, free per action

- It cannot be done once at `prepare` time, because the snapshot is taken per run, under the
  outer lock, from `repo-cache/`. So it is done once per run: `ut_common.py:353`
  (`chmod -R a-w` of the snapshot, about 0.01 s).
- Each action's copy is made writable as it is created: `ut_common.py:280-282`
  (`cp -a --no-preserve=mode --reflink=always`). That gives directories 755 and files 644
  under umask 022, as the entries had before, with no second pass.
- Measured on the 701 entries, three times each: 0.05-0.06 s with or without
  `--no-preserve=mode`, the same as before. A `chmod -R u+w` pass per copy would have cost
  0.01 s and is not used.
- Tests:
  - `test_read_only_snapshot_gives_a_writable_copy`: a test can add and rewrite entries in its
    copy but cannot create anything in the snapshot, the prepared file keeps its content, and
    the copy is deleted.
  - `test_setup_makes_the_snapshot_read_only`: `setup_test_cache` leaves no write bit in the
    snapshot, and `remove_test_caches` still deletes it.
- Real run `harness-b-ro-oracle` (oracle, `//src/test/py/bazel:bazel_fetch_test` and
  `//src/test/shell/bazel:bazel_repository_cache_test`, stamp `20261127T110710`): both pass,
  with 12 and 17 functions. Names and statuses equal `oracle-9.3.2-run2`, all from XML. There
  were 11 wrapper calls for 11 attempts, `left_behind` 0, and the memory note reads high +0,
  max +0, oom_kill +0. `test-repo-caches/` is empty afterwards and the outer cache still has
  701 entries.

### Durable results.json

- The first restart hit my run `harness-b-ro-oracle` (old stamp `20261127T040355`) while it
  wrote results.json: the file was left with 0 bytes, because the data had not reached the disk
  before the rename. `write_json` (`run:668`) now writes, flushes and fsyncs the temporary
  file, renames it, and fsyncs the directory. A crash leaves the old file or the new one.
- Not unit-tested (it would need a crash). The real runs since then wrote their results with it.

### Restarts: what was left, what I removed

- After each restart I found no outer lock holder (`locks/outer.holder.json` absent), no
  registered client (`locks/clients/` empty), no copy under `test-repo-caches/`, and no harness
  process.
- First restart: `harness-b-ro-oracle` had a 0-byte results.json. Second restart: the rerun of
  that label, started at 04:02:47 (clock corrected after the reboot), was cancelled by the
  session teardown at 04:04:58 while the outer Bazel was rebuilding. Its `finally` wrote the
  memory note and deleted its test caches; it left no results.json.
- Both times I removed only my own leftovers, by full path:
  `/home/liamwarfield/.cache/blaze/upstream-test-results/harness-b-ro-oracle` and
  `/home/liamwarfield/.cache/blaze/upstream-tests/locks/label-harness-b-ro-oracle.lock`. Then
  I ran the label again (above).
- Also removed: my superseded reparse copies `~/.cache/blaze/work/harness-b/reparse2`,
  `reparse3` and `reparse4`. `reparse5` is the evidence for the table above.
- After the first restart, `git` and the unit tests (61 passed) showed no half-written edit
  in my files.

### Unit tests

`python3 -B scripts/upstream-tests/test_run.py`: **61 passed, 0 failed, 0 skipped** (54 in
round 2).

### Final files root should commit (sha256 of the working tree)

| file | sha256 |
| --- | --- |
| `scripts/upstream-tests/run` | `c8e3f16aa11931d41be6c0d9222e086a45801fe9de920042a97a0eef3903604f` |
| `scripts/upstream-tests/ut_common.py` | `b77317f479f53ca6b48919cf4ab822a8ecdc1cd564d024e917357543447596f5` |
| `scripts/upstream-tests/compare` | `49d00444a19c2684915e4a7603e404b7f8738ffaabd292658d16f3a66175090a` |
| `scripts/upstream-tests/summarize` | `9730bf262fcd3fc5cb051f08dad8649b8094c0b91a7724a676673725d0a29104` |
| `scripts/upstream-tests/prepare` | `0f70e7564fbe9eabd54849c37a2f3147a90e84ea1b1df58764055243787fa5ad` |
| `scripts/upstream-tests/test_run.py` (new) | `8e349dce48f021962a03630b7a8d7c134eda50019ed160e70b80433792c6affa` |
| `docs/upstream-tests.md` | `d3869ecb2158b72de9739aa92fccd4c7fee65d2f0a49f2248b6ec2dff46faa8c` |
| `corpus/upstream-tests/README.md` | `040f72c9ff46cd54619c405dae0e7e4db2db92af7fda75a45d092ca2ce51e379` |
| `docs/reviews/2026-11-27-harness-batch-b.md` | this file, as committed (its hash cannot be stated inside itself) |

- `docs/upstream-tests.md` still holds root's uncommitted correction note, untouched. In this
  round I changed only its "Method" (read-only snapshot) and "Harness problems" item 2 (the
  timeout ruling, with the counts above). In the README I changed only "Environment" and
  "Reading results".
- `compare check` compares a run's `scripts_sha256` (`run`, `ut_common.py`) with HEAD, so the
  baseline runs should start after this commit.

### Open (round 3)

1. The oracle labels move 2 names, not 0 (explained above; both on the flaky list).
2. `write_json`'s durability is not unit-tested (it needs a crash).
3. Unchanged from earlier rounds: audit-3 A-4, A-5, A-6 and A-9, and the possibly stale
   `FLAKY_DOC` text.
