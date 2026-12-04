# Audit of harness batch C (upstream-test harness)

Date 2026-12-04. Regression auditor (Fable 5.2), read-only. Subject: the copy
`~/.cache/blaze/work/harness-c/` (not installed), its diff against the installed files, and the
implementer's report. Installed files are those of `c9b3ec51`; HEAD moved to `dba4a9e5` while I
worked, with `scripts/upstream-tests/` and `corpus/upstream-tests/` unchanged and clean. No
Cargo, no suite run, no Bazel or Blaze process. My scratch: `~/.cache/blaze/work/audit-harness-c/`.

## Verdict: PASS, with conditions K1 to K6

No listed function can be passed by a faithful port, and the printed totals are right. Two S2
findings (H-7, H-8) are masked today; K4 guards H-7 until it is fixed. Three of the 20 functions
are "doubtful" (a Blaze-native substitute, not a port, could satisfy their weak assertions); I
recommend keeping them listed, and K6 makes that visible.

Bound to these bytes (unchanged from my first to my last read):

| file | sha256 |
| --- | --- |
| `upstream-tests/categories.py` | `f6c2d4b0ce06a0760702ac0497b24bc0d32b3772b96567f7f5c83aa1ee9d9a00` |
| `upstream-tests/compare` | `b75e2b981c1020e50b8977e7cb99887c588d28adaba46f543d8f5cf3bfb17514` |
| `upstream-tests/run` | `73f746c527aa2d1837409f684b6e274a218be33c4210aa178ede35c087115137` |
| `upstream-tests/summarize` | `a1280a599fb8809b38fd843ce8f10466774e67265022809f6e965ca97459bf9f` |
| `upstream-tests/ut_common.py` | `54cc0ff542583bc60c79b32ec2a343f7a6a15b311129df043cd93250cef3f6b0` |
| `upstream-tests/test_run.py` | `af58877146af50ed585318d020ad3c6ea5e55ed0b523749f39816e63f9bb666a` |
| `upstream-tests/prepare` (unchanged) | `0f70e7564fbe9eabd54849c37a2f3147a90e84ea1b1df58764055243787fa5ad` |
| `upstream-tests/oom-guard` (unchanged) | `b1e266803e13c3dc99ee6e51bebd592224c1076fc446652811134e383d29fdfc` |
| `README.md` (for `corpus/upstream-tests/README.md`) | `f0b05b7c484bee527ea94062198b6f5b758ee2d216958a1519254e21fe430950` |
| `batch-c.diff` | `936d3b6c7b05d68fa637badc8538b83761c71d7e76bc04ec10d82e3230baf823` |
| `REPORT.md` | `9f947154bf802d739cdd5faf3064085afccf9a01c11f2f8ead90f97d667aa13f` |
| baseline `oracle-9.3.2-v2.json` (copy equals the committed file) | `34beb1b9138064917352b44aa0c42efaae8856762d4eb9ad934754bebd455533` |

`batch-c.diff` is exactly `diff -u` of the installed files against the copy (I rebuilt it and
compared bytes). Everything in it belongs to C1, C2 or C3.

## C1. The 20 functions, one by one

Lines are of the pinned source under `src/test/`. "JVM-bound": nothing but a JVM can produce
what the test reads. "Doubtful": the test's assertion does not itself need JVM output, but the
only way to satisfy it without a JVM is a new Blaze-native measurement or a changed command,
which is a redesign, not a port. No function is "attainable by a port".

| # | function | what the test needs | verdict |
| --- | --- | --- | --- |
| 1 | `discard_graph_edges_test#test_packages_cleared` | `shell/integration/discard_graph_edges_test.sh:51` takes the JDK's `jmap`; a genrule runs `jmap -histo:live <server pid>` (`:209`); `:244-260` need counts of `Package`, `GlobsValue`, `eval.Module`, `RuleConfiguredTarget` instances | JVM-bound |
| 2 | `…#test_packages_cleared_nobatch` | `:386-394` calls #1 | JVM-bound |
| 3 | `…#test_packages_cleared_implicit_noincrementality_data` | `:396-401` calls #1 | JVM-bound |
| 4 | `…#test_actions_not_deleted_after_execution` | `:412-418`: `jmap` histogram must show `GenRuleAction` | JVM-bound |
| 5 | `…#test_rules_with_no_actions_deleted_if_not_top_level` | `:440-442`, `:448-450`: `RuleConfiguredTargetValue` counts 2 then 1 | JVM-bound |
| 6 | `…#test_aspects_with_no_actions_deleted_if_not_top_level` | `:473-475`, `:481-483`: `AspectValue` counts 2 then 1 | JVM-bound |
| 7 | `nonincremental_builds_test#test_inmemory_state_present_after_build` | `nonincremental_builds_test.sh:115-119`: `jmap` histogram holds `GenRuleAction`, `InMemoryNodeEntry` | JVM-bound |
| 8 | `…#test_inmemory_state_absent_after_build_with_nokeep_state` | `:129-138`: `jmap` must run (errexit) and show neither class | JVM-bound |
| 9 | `discard_analysis_cache_test#test_aspect_and_configured_target_cleared` | `discard_analysis_cache_test.sh:185-191`, `:197-203`, `:215-221`: `jmap` counts of `RuleConfiguredTarget` and `lib.packages.Aspect` | JVM-bound |
| 10 | `dump_test#test_memory_shallow` | `dump_test.sh:81-83`: `"net.starlark.java.eval.Module": 1`, a per-class count of heap objects | JVM-bound |
| 11 | `dump_test#test_memory_full` | `:97-103`: `"…skyframe.PackageValue": 1` twice, per-class counts | JVM-bound |
| 12 | `dump_test#test_memory_needle` | `:112-115`: a heap path to an object of a named Java class | JVM-bound |
| 13 | `dump_test#test_memory_transitive` | `:133-134`: `InputFileConfiguredTarget": 2`, per-class count | JVM-bound |
| 14 | `dump_test#test_memory_summary` | `:60-62`: only the text `objects,.*bytes retained`. Both numbers come from `ObjectGraphTraverser` (reflection) and JVM object sizes (`DumpCommand.java:682`, `MemoryAccountant.java:109`) | doubtful |
| 15 | `dump_test#test_memory_after_build` | `:143-150`: `skyframe_memory.json` must hold the key `ACTION_EXECUTION:…label=//a:g`. The file is `key: {objects, bytes}` from the same walk (`BuildTool.java:705-760`, `SkyframeMemoryDumper.java:280-350`); the values are not checked | doubtful |
| 16 | `command_profiler_test#test_alloc_profiler_enabled` | `shell/bazel/command_profiler_test.sh:57-62`: only that `alloc.jfr` exists. Java sends `start,event=alloc,…` (`CommandProfilerModule.java:159-164`); Bazel's own bundled library answers "Profiling event is not supported with non-Java processes" (string in `linux-x64/libasyncProfiler.so` of `A-server.jar`, and in the Blaze log). The library has a native event `nativemem`, which is another command | doubtful |
| 17 | `command_profiler_test#test_lock_profiler_enabled` | same test with `lock` (Java monitors). The bundled library has no native lock event | JVM-bound |
| 18 | `client_test#test_local_startup_timeout` | `shell/integration/client_test.sh:579-580`: the server must hang at start because of `-agentlib:jdwp=…,suspend=y`; a server that ignores JVM arguments starts, and the test fails with "bazel should have exited non-zero" (`:585`) | JVM-bound |
| 19 | `bazel_java_test#test_server_javabase` | `shell/integration/bazel_java_test.sh:32-41`: the client must run a fake `bin/java` in place of the server; `:48` wants `java-home` of the embedded JDK. Honouring the flag means replacing Blaze's server by an arbitrary program; it has no meaning for a server that is not a Java program | JVM-bound |
| 20 | `remote_repo_contents_cache_test#…testMemoryPressureRestartDuringCachedFetch` | `py/bazel/bzlmod/remote_repo_contents_cache_test.py:2092-2096`, `:2116-2121`: the fetch must be interrupted "due to memory pressure". The only source of that event is a JMX garbage-collection notification (`MemoryPressureListener.java:101-135`, `HighWaterMarkLimiter.java:62`) | JVM-bound |

Evidence from `blaze-2a0c6b0-daemon`: all 20 fail at the JVM step itself (empty `jmap` count,
`dump failed`, the library's refusal, "the cake is a lie" not found, `interrupted=False` five
times). None fails earlier for another reason.

On the three doubtful ones. They fall under the ruling's wording (they inspect the JVM heap or
profile JVM allocations), and the user was shown the groups by name ("`dump --memory` 6, alloc
and lock profilers 2"). A port cannot pass them: the Java prints measurements of JVM objects,
and AGENTS.md forbids a guessed value. They could pass only with a Blaze-native substitute
(sizes of Rust values; `event=nativemem`), as root accepted for SIGQUIT's thread dump. That is
a choice for the user, not a counting error. Note also that #15 stops today at an `unported!`
site (`BuildTool.dumpSkyframeMemory`), which ruling (4) of 2026-12-03 wants ruled row by row.

## The counting, recomputed by hand

My own script (`recompute.py`, does not import `compare`) reads the baseline's `passing` and
`flaky` lists and each label's `functions` and `targets` records.

- Baseline: 2,891 passing functions, 213 passing targets, 25 and 2 flaky, no overlap. All 20
  listed names are passing and none is flaky.
- Each label's flat `results` map equals its `functions` and `targets` records (0 differences).

| label | functions: retained / lost / absent / not applicable | targets: retained / lost / not applicable |
| --- | --- | --- |
| `blaze-2a0c6b0-daemon` | 2,866 / 5 / 0 / 20 (sum 2,891; 2,871 counted) | 209 / 3 / 1 (sum 213; 212 counted) |
| `blaze-ebfc600-daemon` | 2,855 / 16 / 0 / 20 | 202 / 10 / 1 |

These equal the copy's `compare` output (run by me through the layout; exit code 1 for both)
and the implementer's `dry-*.txt`. The lost names equal the report's lists. All 20 listed
functions have status `fail` in both labels.

Targets. `dump_test` is the one fully listed target (6 of 6). Five targets are retained as
`PARTLY-NA` in `2a0c6b0` and two in `ebfc600`. For each I checked the shard records
(`shards.py`): every failing shard holds a failing listed function, and no other recorded
function fails. `client_test` stays lost (shard 8, `test_sigquit`). `bazel_java_test` is not a
passing target in the baseline, so it is in no target count. None of the eight targets has a
flaky function.

Other checks, with made-up files (`fake/`, the unit tests' two-name list):

- A listed name is never retained, lost, absent or new, whatever its status. A listed name
  that passes prints the WARNING and is not counted as new.
- The start check works for a summary base (a missing or flaky listed name stops `compare`),
  for `compare check` (against the committed v2) and for `summarize`.
- `summarize` on `oracle-9.3.2-iso-r1` to `-r3`, written to my scratch: only `counts` and the
  new `not_applicable` key differ from the committed v2. `passing` is unchanged. Functions
  2,527 + 364 = 2,891 pass, 2,508 + 363 = 2,871 counted; targets 185 + 28 = 213, 212 counted.
- `compare check` on the two labels: `C2 ok`, `NA ok`, and `C3 NOT MET` only because the
  layout has no git, as the report says.
- Two-argument exit code: 1 when anything is lost or absent, else 0. The stale-entry warning
  does not change it (S4 below); `compare check` fails on it.

## C2. `slots`

- The path is formed in `ut_common.test_cache_paths` and the wrapper's `mktemp -d
  "$slots/a.XXXXXXXX"`; the wrapper exports it as `REPOSITORY_CACHE`, and `testenv.sh:331-333`
  and `test_base.py:94-96` write it into the inner bazelrc.
- Cause confirmed in the logs of `oracle-9.3.2-iso-r1` and `blaze-2a0c6b0-daemon`: the only
  "action" in `ui_test#test_version_nobuild_announce_rc`'s output is `…/actions/a.<random>`
  (`ui_test.sh:441`).
- My grep, case-insensitive, over `src/test` and `tools` at the pin: no file contains "slots".
  "slot" occurs only in `tools/test/CoverageOutputGenerator/…/BranchCoverage.java` (comments
  and a method name; not a test pattern).
- Nothing else the harness writes into a test's view contains "action": `actions.log` and
  `repo-cache-actions-<stamp>.log` are named only inside the wrapper text and the results
  directory.
- Old directories: `remove_test_caches` counts both names and deletes the whole run directory;
  `setup_test_cache` calls it first. `test-repo-caches/` is empty now.
- Not verified end to end (no run allowed): K5.

## C3. `--test-filter`

- Cause confirmed. `unittest.bash:141` splits `TESTBRIDGE_TEST_ONLY` on `:`; `:755-772`
  matches each part with `[[ "$t" = $f ]]`. absltest's `_setup_filtering` (`absltest.py:2328-2330`
  in the install base) `shlex`-splits and passes `-k=<part>`; unittest matches
  `__main__.Class.method` with `fnmatchcase`, wrapping a part without `*` in `*…*`. BUILD
  `args` only print the deprecation warning (`:117-131`); a filter wins (`:134-141`).
- The `not_found` recoding is inside the `mode == "filtered"` branch only. It changes the
  invocation's status, which is "not a target result" there; functions still come from the
  XML and the log, so a function that ran and failed stays `fail`. Suite mode cannot reach it.
- False refusals exist: H-8.

## Findings

### S1

None.

### S2

**H-7. `PARTLY-NA` does not ask whether a listed function explains the target's failure.**
`compare` (copy, lines 279-287) retains a non-passing target when its other baseline functions
pass and no other recorded function fails. It never looks at the listed functions or at the
shards. Constructed cases, all printed `retained`, all `lost` before batch C:

| case (`fake/`) | result |
| --- | --- |
| a1: target `fail`, every function passes, the listed one too | retained (with the stale WARNING) |
| a3: target `fail`, the listed function has no record at all | retained, no warning |
| a2, a4: target `timeout` or `incomplete`, listed function fails | retained |

A target that fails for a reason no function shows (a shard that exits non-zero after its
functions passed, a shard cut off) is hidden if it has a listed function. A failing function on
the baseline's flaky list is tolerated too. Masked today: in both labels every failing shard of
every `PARTLY-NA` target holds a failing listed function. It affects the target count only,
never the function count. Fix: retain only when the status is `fail`, at least one listed
function of the target has a recorded failure, and every failing shard holds one; add the
cases above to `test_run.py`. Guard until then: K4.

**H-8. `filter_selection` can refuse a filter that would select tests** (filtered mode only;
no score can come from it).

- Bash negation `[^…]`: Python's `fnmatch` reads `^` as a literal. `test_[^a]*` selects four of
  my five names in bash and one in the harness (`filt.py`); on a target without that one name
  the result is `[]` and the target is dropped.
- A function name with a dot: `SH_FN` reads `\w+`, so
  `subrules_test#test_subrule_attributes_are_not_visible_to_native.existing_rules` is known as
  the name without `.existing_rules`. A filter naming it exactly selects nothing and the run
  is refused. It is the only name of 2,907 in `oracle-9.3.2-iso-r1` that the source reading
  misses.

Twenty other patterns agree with bash, including `[!…]`, ranges, `?`, spaces and empty parts.
The drop is announced by a warning that names the target. Fix: return None (keep the target)
for a part containing `[^`, and read `[\w.]+` in `SH_FN`.

### S3

- The non-JVM steps inside the listed functions are no longer measured anywhere: the final
  `bazel test --track_incremental_state` of #1 to #3, the aspect outputs of #9 (`:211-212`),
  the repository file checks of #20 (`:2110-2114`), and "`version` without the flag does not
  print the magic" of #19. This is inherent in a per-function exclusion.
- `BuildTool.dumpSkyframeMemory` is still an `unported!` site behind #15.

### S4

- `scripts_sha256` in a run record covers `run` and `ut_common.py` only. The list that sets the
  denominator lives in `categories.py`, and `compare` applies it (K3).
- With a results.json as base, a listed name that did not pass there is dropped without a
  count or a line, and the list is not validated. Acceptable for a diagnostic comparison.
- `test_found_no_tests` writes a literal `\n` (two characters), so the `^Ran 0 tests` branch
  of `NO_TESTS` is not tested. `SlotsTest` greps `src/test` only, not `tools`.
- The 23 new tests check behaviour through `compare.main`, `check`, `summarize.main` and
  `filter_selection`, not the implementation. Missing: the H-7 and H-8 cases.
- The random suffix of `a.XXXXXXXX` can by chance contain a short word a test forbids (three
  letters: about 1 in 40,000 per test action). Older than batch C.
- `/home` has 119 GB free, below the 150 GB mark.

## Conditions for root

- **K1. Install.** The installed files have the sha256 of the table; then
  `python3 -B scripts/upstream-tests/test_run.py` reports 86 passed.
- **K2. Figures.** A figure with the new denominator comes from a full suite run under the
  installed scripts that passes `compare check`. The recount of `blaze-2a0c6b0-daemon`
  (2,866 of 2,871 functions, 209 of 212 targets) may be cited only as a recount of a label
  run by harness `a68ef790…`.
- **K3. Wording.** Every figure gives both denominators as the totals line does ("2,871 of
  2,891 baseline functions counted; 20 not applicable") and names the commit of
  `categories.py` and `compare`.
- **K4. Target figures, until H-7 is fixed.** For each `PARTLY-NA` line, every failing shard of
  the target holds a failing listed function, and `compare` prints no WARNING line; otherwise
  the target is counted lost. (`~/.cache/blaze/work/audit-harness-c/shards.py <label>` prints
  this.) A fix of H-7 is re-checked by the same role, that diff only.
- **K5. C2 end to end.** One run of `//src/test/shell/integration:ui_test` with the installed
  scripts on the oracle: `test_version_nobuild_announce_rc` passes. Baseline v2 was recorded
  with `actions/`, so a Blaze pass of that function is `new`, not retained, until a baseline
  is recorded with these scripts.
- **K6. The doubtful three.** The score note names `dump_test#test_memory_summary`,
  `dump_test#test_memory_after_build` and `command_profiler_test#test_alloc_profiler_enabled`
  as excluded although their assertions are format-only, or root puts them to the user.

## Not checked

- No suite run, no Bazel or Blaze process: C2 and the filter path are verified from sources,
  logs and unit tests only.
- `prepare` and `oom-guard` beyond their hashes (equal to the installed files).
- The parts of `run`, `ut_common.py`, `compare` and `summarize` outside the diff (audited in
  batch B at other hashes; the diff is the only change).
- Whether Blaze's present behaviour for `--host_jvm_args` and `--server_javabase` is itself a
  faithful port.
- macOS and Windows branches of the tests.
