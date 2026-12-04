# Harness batch C: upstream-test harness (implementer's report)

Date 2026-12-03. Implementer (Opus 5.5). Installed files read at HEAD `c9b3ec51`
(`scripts/upstream-tests/` and `corpus/upstream-tests/` clean there). All edits are in the copy
`~/.cache/blaze/work/harness-c/`; nothing under `scripts/` or `corpus/` was touched. No Cargo,
no suite run, no git index command. The baseline JSON is unchanged (`cmp` equal).

## How to run the copy

`ut_common.REPO` is three directories above the script, so the copy cannot run from
`harness-c/upstream-tests/` itself (no `UPSTREAM.json` there). I made a small layout of
symlinks, `~/.cache/blaze/work/harness-c/layout/`: `scripts/upstream-tests -> ../../upstream-tests`,
`UPSTREAM.json -> <repo>/UPSTREAM.json`, `corpus/upstream-tests/oracle-9.3.2-v2.json -> ../../../oracle-9.3.2-v2.json`.
Run the tools and tests through it, e.g.
`python3 -B ~/.cache/blaze/work/harness-c/layout/scripts/upstream-tests/test_run.py`. The layout
has no `.git`, so `compare check`'s C3 (scripts' sha256 against HEAD) always reports NOT MET
there. That is expected.

## C1: not-applicable list

**What.** `categories.py`: `NOT_APPLICABLE` maps the 20 names to one-sentence reasons. Each
reason names the tool or flag and the test line at the pin. I read all 20 tests and **all 20 need
a JVM**, so none was left out:

| target | functions | what needs the JVM |
| --- | --- | --- |
| `discard_graph_edges_test` | 6 | `jmap -histo:live` on the server pid (`.sh:51` the tool; `:209` used by `test_packages_cleared`, which `_nobatch` `:386` and `_implicit_noincrementality_data` `:396` call; `:412`, `:440/:448`, `:473/:481`) |
| `nonincremental_builds_test` | 2 | `jmap -histo:live` (`:115`, `:129/:134`) |
| `discard_analysis_cache_test` | 1 | `jmap -histo:live` (`:185`, `:197`, `:215`) |
| `dump_test` | 6 | `dump --memory=...` (`:60`, `:81`, `:97/:101`, `:112/:114`, `:133`), which expects Java class names from the heap walk. `test_memory_after_build` uses `--experimental_skyframe_memory_dump` (`:145`) instead, but `BuildTool.java:922` hands that to `SkyframeMemoryDumper`, the same reflection walk (`ObjectGraphTraverser`) |
| `command_profiler_test` | alloc, lock | `--experimental_command_profile=alloc\|lock` (`:57`) starts async-profiler's JVM allocation and monitor profiling (`CommandProfilerModule.java:110`, `:159`). The test itself only checks that `<type>.jfr` exists (`:60`). I kept both under the ruling because what they profile exists only in a JVM. Blaze's own module also declares them a deviation (`crates/blaze_runtime/src/command_profiler_module.rs:12`) |
| `client_test#test_local_startup_timeout` | 1 | `--host_jvm_args=-agentlib:jdwp=...,suspend=y` (`:579`) |
| `bazel_java_test#test_server_javabase` | 1 | `--server_javabase` (`:40`), and `info` java-home must be the embedded JDK (`:48`) |
| `remote_repo_contents_cache_test#...testMemoryPressureRestartDuringCachedFetch` | 1 | `bzlmod/remote_repo_contents_cache_test.py:2092-2096`: `-Xmx512m` plus `--skyframe_high_water_mark_*`, so GC events drop state; `:2116` expects the restart message |

The set equals the installed `compare`'s 25 lost functions for `blaze-2a0c6b0-daemon` minus the
four tls/mtls functions and `client_test#test_sigquit` (checked with `diff`: identical).

**`compare`** (two-argument form):
- The names form their own class `not-applicable`. They are never retained, lost, absent or
  new, and they are out of the denominator.
- Each totals line now ends with `not-applicable N` and is followed by
  `X of Y baseline <kind> counted; N not applicable`, where Y = retained + lost + absent +
  not applicable.
- A target all of whose baseline functions are listed leaves the target denominator. It gets
  the class `not-applicable`; here that is `dump_test`.
- A target with some listed functions that did not pass is retained when two things hold:
  every other baseline function of it passes, and none of its other recorded functions has a
  status other than pass or skip. It is printed as `PARTLY-NA`. I had to allow `skip` because
  `remote_repo_contents_cache_test` records a Windows-only `skip` function, which does not fail
  a target. Otherwise the target is lost as before. Not measured (`not_run`/`not_found`/missing)
  is still absent.
- When `<base>` is a summary, every listed name must be in its passing list and off its flaky
  list, or compare exits with an error naming them. My choice: there is no such check when
  `<base>` is a results.json, so two Blaze runs can still be compared.
- A listed name that passes in `<new>` prints
  `WARNING <name> is listed not applicable but passes (stale entry ...)`. This does not change
  the exit code of the two-argument form.
- `--all` also prints `N/A <name> -> <status>`.

**`compare check`**:
- At start, it requires every listed name to be in the passing list of
  `corpus/upstream-tests/oracle-9.3.2-v2.json` (new constant `compare.BASELINE`).
- A new per-label condition `NA`: no listed function passes. Otherwise it prints
  `NA warning: ... is listed not applicable but passes` and exits 1.

**`summarize`**:
- Refuses runs in which a listed name does not pass in every run.
- Keeps the listed names in `passing`.
- Writes `"not_applicable": {"functions": {name: reason}, "targets": [...], "rule": ...}`.
- Adds `not_applicable` and `pass_counted` beside `pass` for functions and targets in each
  suite's counts.

## C2: the per-action cache directory

The path is formed in `ut_common.py`, in `test_cache_paths` (formerly `.../actions`) and in the
wrapper template (`mktemp -d "$actions/a.XXXXXXXX"`). `testenv.sh` writes the copy's path into
the inner bazelrc as `--repository_cache`, and `bazel version --announce_rc` prints it, so
`ui_test.sh:441` `expect_not_log "action"` failed. The evidence is a log of run `i3-b32-dge2`:
`Using repository cache at .../test-repo-caches/20261203T185425/actions/a.yldjBPY6`.

**New word: `slots`** (new constants `u.SLOTS = "slots"` and `u.LEGACY_SLOTS = "actions"`).
Greps I ran:
- `grep -rn "slots" ~/.cache/blaze/src/bazel-9.3.2/src/test | wc -l` → 0, over all files.
- The same grep over `tools/` → 0.
- `grep -rni --include=*.sh --include=*.py "slot" src/test/shell src/test/py` → 0.

Other candidates: "copies" has 7 hits and "private" has 63.

Changes:
- The wrapper placeholder is renamed `{slots}`.
- `remove_test_caches` counts and deletes leftover run directories with either `slots/` or the
  old `actions/`. It deletes the whole run directory as before, so there is no migration.
- The log file `actions.log` and the results file `repo-cache-actions-<stamp>.log` keep their
  names, since tests never see them.
- `TEST_CACHE_DOC` and the layout docstring explain why the directory is named this way.

## C3: `run --test-filter` "finds no tests"

**Cause.** It is not `args`. The filter's syntax is wrong for the test frameworks, which read
`--test_filter` from `TESTBRIDGE_TEST_ONLY`:
- unittest.bash splits it on `:` (`unittest.bash:141`) and matches each part against the whole
  name with `[[ "$t" = $f ]]`, a bash glob (`:755-772`).
- absltest `shlex`-splits it on whitespace and passes each part to unittest's `-k`, matched
  against `__main__.Class.method`.

Evidence from every filtered label under `upstream-test-results`:
- The three that found nothing used regular-expression or comma separators:
  - `i3-b32-dge`: `a|b|c|d`
  - `i3-b32-dge2`: `a,b,c,d`
  - `i3-fsoff-bwtb`: `test_downloads_toplevel$|...`
  In each, every shard logged `** No tests found.`
- `build_without_the_bytes_test` has no `args` and still found nothing.
- `bazel_java_test` has `args` and its filter `test_one_version` worked (`i3-repro-9266a37`).

`discard_graph_edges_test` has `args = ["$(JAVABASE)"]`. That makes unittest.bash print
"Passing test names in arguments (--test_arg) is deprecated" (`:118-131`), which looks like the
cause but is harmless. The arguments become TESTS only when they start with `test_`, and a filter
wins anyway (`:135-139`).

**Fix in `run`:**
- `filter_selection` matches a filter against a target's source functions the way the
  framework would:
  - shell: split on `:`, then `fnmatchcase` against the whole name.
  - py: `shlex.split`, then `*part*` unless the part has `*`, then match against
    `__main__.<name>`.
  - It returns None (cannot tell) for a shell extglob or a backslash.
- `check_filter` runs in filtered mode before anything is written, and before `--dry-run`
  output:
  - A target where the filter selects none of its functions is not run, and a warning explains
    the syntax.
  - If none is left, the run is refused.
  - Targets whose functions cannot be read are kept.
- Safety net: a filtered invocation whose status is `fail` and in which every shard log matches
  `NO_TESTS` is recorded as `not_found`, with an `error` note, instead of `fail`.
- `run help` explains the syntax.
- Dry check on the copy: the `|` filter of `i3-b32-dge`, over `discard_graph_edges_test` and
  `build_without_the_bytes_test`, gives two warnings and `refused: ... selects no test function
  in any selected target`. The `:` form, and a py filter on `remote_repo_contents_cache_test`,
  give `(dry run: mode filtered, 1 targets; nothing written)`.

## Diff summary (`diff -u` against the installed files: `~/.cache/blaze/work/harness-c/batch-c.diff`)

| file | + / - lines | what |
| --- | --- | --- |
| `categories.py` | +82 / -0 | `NOT_APPLICABLE` (20) and its doc comment |
| `compare` | +97 / -8 | not-applicable class, denominators, PARTLY-NA, stale-list error, pass warning, `check` NA condition, usage |
| `summarize` | +27 / -3 | refusal of stale names, `not_applicable` section, `not_applicable`/`pass_counted` counts, usage |
| `run` | +75 / -1 | `filter_selection`, `check_filter`, `found_no_tests`, `not_found` for filtered invocations, `import shlex`, usage |
| `ut_common.py` | +28 / -13 | `slots/` instead of `actions/`, `SLOTS`/`LEGACY_SLOTS`, legacy counting, docs |
| `test_run.py` | +311 / -15 | 23 new tests; wrapper tests use `slots`; `Tmp` empties `compare.NOT_APPLICABLE` for the made-up baselines |
| `README.md` (corpus copy) | +42 / -2 | slots note, "Not applicable (20 functions)" section, `--test-filter` syntax |
| `prepare`, `oom-guard`, `oracle-9.3.2-v2.json` | unchanged | |

sha256 of the copies:

| file | sha256 |
| --- | --- |
| `categories.py` | `f6c2d4b0ce06a0760702ac0497b24bc0d32b3772b96567f7f5c83aa1ee9d9a00` |
| `compare` | `b75e2b981c1020e50b8977e7cb99887c588d28adaba46f543d8f5cf3bfb17514` |
| `run` | `73f746c527aa2d1837409f684b6e274a218be33c4210aa178ede35c087115137` |
| `summarize` | `a1280a599fb8809b38fd843ce8f10466774e67265022809f6e965ca97459bf9f` |
| `ut_common.py` | `54cc0ff542583bc60c79b32ec2a343f7a6a15b311129df043cd93250cef3f6b0` |
| `test_run.py` | `af58877146af50ed585318d020ad3c6ea5e55ed0b523749f39816e63f9bb666a` |
| `README.md` | `f0b05b7c484bee527ea94062198b6f5b758ee2d216958a1519254e21fe430950` |

## Tests

- Copy, through the layout: `python3 -B ~/.cache/blaze/work/harness-c/layout/scripts/upstream-tests/test_run.py`
  ran 86 tests: OK. 86 passed, 0 failed, 0 skipped.
- Installed (HEAD `c9b3ec51`), as the reference: 63 passed.
- New tests:
  - `NotApplicableTest`, 13 tests. It covers the class and denominators, the thousands
    separator, a target lost on another failure, a target lost on a failing new function, skip
    allowed, absent kept, the stale-name error, a flaky name rejected, a results base not
    checked, the pass warning, check failing on a listed pass, check refusing a stale list, and
    the real list being in the committed v2 baseline (20 names, one sentence each).
  - `SummarizeNotApplicableTest`, 2 tests.
  - `SlotsTest`, 2 tests: the grep of the pinned `src/test` for the word, and old plus new
    directories counted and deleted.
  - `TestFilterTest`, 6 tests: the shell separators, whole-name globs and extglob, py
    whitespace and substring, `check_filter` dropping and refusing, the real
    `discard_graph_edges_test` sources (`|` and `,` select nothing, `:` selects the four), and
    `found_no_tests`.
- None of them needs Bazel or a suite run.

## Dry check of C1 (copy's `compare`, read-only results)

Files: `~/.cache/blaze/work/harness-c/dry-<label>.txt` (and `-all.txt` with `--all`).

```
$ compare corpus/upstream-tests/oracle-9.3.2-v2.json blaze-2a0c6b0-daemon
new  .../blaze-2a0c6b0-daemon/results.json
     mode suite, 237 of 237 default targets ran
targets   retained 209  lost 3  absent 0  new 0  flaky-in-base 2  not-applicable 1
          212 of 213 baseline targets counted; 1 not applicable
functions retained 2866  lost 5  absent 0  new 0  flaky-in-base 25  not-applicable 20
          2,871 of 2,891 baseline functions counted; 20 not applicable
  LOST   //src/test/shell/bazel/remote:remote_execution_mtls_test -> fail
  LOST   //src/test/shell/bazel/remote:remote_execution_mtls_test#test_remote_grpc_cache -> fail
  LOST   //src/test/shell/bazel/remote:remote_execution_mtls_test#test_remote_grpcs_cache -> fail
  LOST   //src/test/shell/bazel/remote:remote_execution_tls_test -> fail
  LOST   //src/test/shell/bazel/remote:remote_execution_tls_test#test_remote_grpc_cache -> fail
  LOST   //src/test/shell/bazel/remote:remote_execution_tls_test#test_remote_grpcs_cache -> fail
  LOST   //src/test/shell/integration:client_test -> fail
  LOST   //src/test/shell/integration:client_test#test_sigquit -> fail
  PARTLY-NA //src/test/py/bazel:remote_repo_contents_cache_test -> fail; retained on its other 37 baseline functions (all pass; 1 not applicable)
  PARTLY-NA //src/test/shell/bazel:command_profiler_test -> fail; retained on its other 3 baseline functions (all pass; 2 not applicable)
  PARTLY-NA //src/test/shell/integration:discard_analysis_cache_test -> fail; retained on its other 4 baseline functions (all pass; 1 not applicable)
  PARTLY-NA //src/test/shell/integration:discard_graph_edges_test -> fail; retained on its other 19 baseline functions (all pass; 6 not applicable)
  PARTLY-NA //src/test/shell/integration:nonincremental_builds_test -> fail; retained on its other 2 baseline functions (all pass; 2 not applicable)
rc=1
```

This is as expected: 2,866 retained, 5 lost, 20 not applicable. Targets went from 204 retained /
9 lost to 209 / 3, with 1 not applicable (`dump_test`).

```
$ compare corpus/upstream-tests/oracle-9.3.2-v2.json blaze-ebfc600-daemon
targets   retained 202  lost 10  absent 0  new 0  flaky-in-base 2  not-applicable 1
          212 of 213 baseline targets counted; 1 not applicable
functions retained 2855  lost 16  absent 0  new 0  flaky-in-base 25  not-applicable 20
          2,871 of 2,891 baseline functions counted; 20 not applicable
  LOST lines (16 functions): remote_repo_contents_cache_test 2 (testLostRemoteFile_build,
  testMaterializedFileIsNotTreatedAsDirtied), build_without_the_bytes_test 3, mtls 2, tls 2,
  remote_execution_test 1, command_profiler_test cpu + wall, aspect_test 1, client_test#test_sigquit,
  discard_graph_edges_test#test_dump_after_discard_incrementality_data, loading_phase_tests 1
  PARTLY-NA discard_analysis_cache_test (4 other functions pass), nonincremental_builds_test (2)
rc=1
```

`compare check blaze-2a0c6b0-daemon blaze-ebfc600-daemon` (copy) gives `C2 ok, C3 NOT MET,
NA ok` for both. C3 fails only on `scripts_sha256 ..., committed {'run': '', ...}`, because the
layout has no git. No listed function passes in either label.

## Notes for root and the auditor

- Once these scripts are installed, every older label fails `compare check` C3 (scripts'
  sha256), as with any harness change. A figure needs a new run.
- With C2 installed, `ui_test#test_version_nobuild_announce_rc` can pass on both binaries. In
  `oracle-9.3.2-v2.json` it is not in the passing list (it failed in the oracle runs), so a
  Blaze pass shows up as `new` until a baseline is recorded with these scripts.
- In the two-argument `compare`, the stale-entry warning does not change the exit code. Only
  `compare check` fails on it, as the task asked.
- I made the stale-list error apply only to summary bases, plus `check`'s fixed baseline and
  `summarize`. Comparing two results.json files does not stop on it.

## Not done / open

- Nothing was run against Bazel. C2 and C3 are checked by unit tests, the pinned sources and
  the existing logs, not by a suite run. Root's run of `//src/test/shell/integration:ui_test`
  (and a filtered run, e.g. `--test-filter 'test_dump_after_discard_incrementality_data:test_switch_back_and_forth'`
  on `discard_graph_edges_test`) with the installed scripts is the end-to-end check.
- `filter_selection` does not model bash extglob. For such a pattern it keeps the target instead
  of deciding.
- Files I created: `~/.cache/blaze/work/harness-c/` (the copies, `layout/` symlinks,
  `dry-*.txt`, `batch-c.diff`, this report) and a note
  `/tmp/claude-1000/.../scratchpad/lost20.txt`. I removed a `__pycache__` that my own
  `python3 -c import categories` created in the copy.
