# Upstream integration tests: oracle baseline (Bazel 9.3.2)

Bazel's own shell and Python integration tests (`src/test/shell/**`, `src/test/py/bazel/**` at the
pin), run unmodified against a chosen binary by `scripts/upstream-tests/`. `oracle-9.3.2.json` is
the baseline for the pinned real Bazel on this machine. Its `passing` list is the target Blaze has
to reach.

## Method

- **Outer Bazel.** The pinned oracle runs `bazel test` in a patched copy of the pinned source
  (`~/.cache/blaze/work/upstream-src`). The patch changes one thing: `//src:bazel` (runfiles path
  `io_bazel/src/bazel`, which `src/test/shell/bin/bazel` and `test_base.py` run) becomes a copy
  of the binary under test, named by `--repo_env=BLAZE_UNDER_TEST` through the repository rule
  `@blaze_under_test` (`ut_common.py`). Everything else in the test runfiles is upstream's own
  build. Because the outer Bazel runs the tests itself, `test-setup.sh`, `TEST_TMPDIR`, sharding,
  timeouts, `XML_OUTPUT_FILE` and the sandbox all behave as upstream's CI has them; the
  harness reimplements none of this. Its one addition is the `--run_under` wrapper that gives
  each test action its own repository cache (see Environment). A hand-built runfiles tree with a symlink swap would have
  to copy all of that environment.
  Running a script binary that prints a marker made every inner `bazel` call print the marker.
  Switching back to the oracle restored the passes.
- **Environment** follows `.bazelrc` `ci-linux`. The oracle builds `//src:test_repos` into its
  repository cache once, as CI does (`prepare`). Tests get `REPOSITORY_CACHE`. On CI that is
  the outer build's own cache, writable, for one CI job. Here (since harness batch B,
  2026-11-27) every test action gets a private reflink copy of the outer cache's downloads with
  an empty repo contents cache (the run's snapshot is read-only, each copy writable), made by
  the `--run_under` wrapper
  `~/.cache/blaze/upstream-tests/run-under/repository-cache` and deleted when the test returns.
  Nothing a test writes reaches another shard, target or run (`TEST_CACHE_DOC` in
  `ut_common.py`). The copies live in `test-repo-caches/<stamp>/slots/` (harness batch C;
  before, `actions/`): the copy's path is the inner bazelrc's `--repository_cache`, which
  `--announce_rc` prints, and `ui_test#test_version_nobuild_announce_rc` fails on any output
  containing "action", so it failed on every binary, the oracle included. `grep -rli slots`
  over the pinned `src/test` finds nothing. Old run directories with `actions/` are counted and
  deleted as before. Before that, tests shared one writable cache across runs; it had kept
  1,479 test downloads in the outer cache since 2026-11-18, which `prepare clean-cache`
  found and removed (the outer build uses the other 701, exactly what `prepare` downloaded).
  The baseline `oracle-9.3.2.json` below was recorded under that shared cache. Tests also get
  `TEST_INSTALL_BASE` (shared per binary sha256), `REMOTE_NETWORK_ADDRESS=bazel.build:80`,
  `PATH`, and `--sandbox_default_allow_network=false`. Tests tagged `requires-network` keep the
  network.
  Every run uses `--nocache_test_results --flaky_test_attempts=1`, so each test runs exactly
  once.
- **Resources.** Each run is one systemd unit: `MemoryMax=14G`, `MemorySwapMax=0`,
  `OOMPolicy=continue`, `--jobs=8`, `--local_test_jobs=6`, outer JVM `-Xmx3g`. `oom-guard`
  raises `oom_score_adj` on every process except the outer Bazel. If the unit hits its memory
  cap, the kernel kills one test's inner Bazel rather than the whole run. `results.json` records
  the run's `oom_kill` count.
- **One run at a time.** Every run shares one outer Bazel server and output base, the outer
  repository cache and the `--run_under` wrapper, the install bases and `bazel-testlogs`. `run` (and `prepare`) therefore hold an exclusive lock,
  `~/.cache/blaze/upstream-tests/locks/outer.lock`, from before they touch any of it until the
  logs are copied out. A second run prints the holder (label, pid, start time) and waits. Each
  label's results directory has its own lock. Before it resets anything, a run also waits for
  processes that use the shared state without the lock: harness scripts started before the lock
  existed, and outer clients or per-function drivers left running by a killed `run`.
- **Result modes.** A label holds results of one mode, recorded as `mode` in `results.json`.
  `run` refuses a run of another mode into it, and refuses results from another binary.
  `suite` (the default) runs whole targets with upstream's sharding and is the only mode whose
  totals are comparable with a full run. `filtered` (`--test-filter`) and `per-function`
  record functions only. `per-function` (`--per-function`) runs each test function of the
  selected targets as its own `bazel test --test_filter=<fn> --test_sharding_strategy=disabled`
  (unittest.bash and absltest read the filter from `TESTBRIDGE_TEST_ONLY`), so that one
  function's oversized failure log cannot stop the rest of its script through unittest.bash's
  XML writer. The tests themselves run unmodified. `compare` prints each side's mode and
  coverage, and marks anything but a complete suite-mode run of every target as PARTIAL.
  `summarize` refuses such runs.
- **Reading results.** A target whose build fails is `build_fail`. The BEP `targetCompleted`
  event then carries only a `failureDetail`, since proto3 leaves `success: false` out.
  `compare` counts its oracle-passing functions as lost, with reason
  `build_fail (target did not build)`. A test.xml that is not well-formed (terminal escape codes
  in failure text) is parsed again with the characters XML 1.0 forbids removed
  (`source: xml-sanitized`). When the XML is not the framework's finished report (it does not
  parse, unittest.bash's XML writer overflowed, the test was killed, or Bazel wrote a stand-in),
  functions it lacks are read from test.log (`source: log`), only from the framework's own
  lines at function boundaries; a `FAILED` line for a name always wins, and anything
  ambiguous is left unmeasured, never passed (`parse_log` in `run`). A function that was
  running when a timeout killed its shard (unittest.bash's `<fn> FAILED: terminated by
  signal` in its own segment) is failed with `cause: timeout`; functions that never started
  stay unmeasured. Functions an XML
  writer overflow left unmeasured can be rerun alone with `run rerun-unmeasured`; those
  results stay in results.json `rerun` and never enter a total. `run reparse --label` applies the same rules
  to existing results. A run whose outer Bazel did not finish (no BEP last message) is recorded
  with `complete: false` and exits 2, and it never overwrites an earlier result with `not_run`.
- **Selection.** `tests(//src/test/shell/... + //src/test/py/bazel/...)` gives 251 targets
  (218 shell, 33 py). 14 are excluded, 237 run.

| Excluded | Count | Why |
| --- | ---: | --- |
| `manual` | 8 | not run by upstream CI either |
| `binary-variant` | 2 | `minimal_jdk_test`, `nojdk_startup_options_test` need from-source `bazel_jdk_minimal`/`bazel_nojdk` builds, which the harness does not swap |
| `source-artifact` | 3 | the two `bazel_bootstrap_distfile*` tests and `jdeps_test` test Bazel's source tree and server jar, not the binary |
| `self-build` | 1 | `bazel_determinism_test` builds all of Bazel twice (eternal timeout). This is the capstone; run it with `--include-excluded` |

## Baseline

Four full runs of the oracle (sha256 `2e14c55c…`) on Fedora 44 x86-64 with 16 cores. Runs
`oracle-9.3.2` and `oracle-9.3.2-run2` used the final harness. `-v0a` and `-v0b` ran earlier,
when the tests shared the outer repository cache. A name counts as **pass** only if it passed in
all four runs, and as **flaky** if it passed in some of them.

| Suite | Targets run | Pass | Vacuous | Flaky | Fail | Functions seen | Functions pass | Flaky | Not pass |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| shell | 205 | 184 | 10 | 4 | 7 | 2,561 | 2,515 | 38 | 8 |
| py | 32 | 27 | 4 | 1 | 0 | 367 | 363 | 1 | 3 (Windows-only skips) |
| **total** | **237** | **211** | **14** | **5** | **7** | **2,928** | **2,878** | **39** | **11** |

Wall time per full run was 41 to 45 minutes (2,474 s, 2,559 s, 2,719 s, 2,495 s). The tests add
up to about 4 hours of serial time. The one-time `prepare` (fetch, then build every test target
and `//src:test_repos`) took 4.5 minutes once the modules were fetched.

**Vacuous** (14) means the target passes without running a test function on Linux. Nine are
Windows-only, three are macOS-only, and two never run their suite upstream
(`bazel_java_test_no_windows`, `cc_import_starlark_test`). Any binary passes them, so they are
not in `passing`.

### Failure categories (fail in every run)

| Category | Targets | Functions | Cause |
| --- | ---: | ---: | --- |
| host-gcc-gcov | 3 | 3 | `bazel_cc_code_coverage_test`, `bazel_coverage_cc_{head,released}_test_gcc`: GCC 16.2's gcov output differs from the expected text. Upstream CI also skips these on Rocky 8 because of its gcov version. |
| host-no-clang | 2 | 2 | `cc_integration_test#test_external_repo_lto` and `path_mapping_test#test_path_stripping_cc_remote` need clang, which is not installed. |
| host-jdk | 1 | 1 | `bazel_java_test#test_javabase`: `@local_jdk` follows the host `javac`, which is temurin 11 (`java` is 25). VanillaJavaBuilder needs Java 17 or later. |
| release-binary | 1 | 2 | `info_test#test_info`, `#test_multiple_keys` expect `release: development version` from a from-source build. The oracle is a release build. |

No test failed for network, docker, Android SDK, remote or macOS/Windows reasons. At 9.3.2 those
tests either skip themselves on Linux (the vacuous ones) or pass with the CI-style repository
cache. Of the 43 `requires-network` targets, 38 pass. Of the other five, three are flaky, one is
vacuous (macOS-only), and one is `path_mapping_test` (needs clang).

### Flaky (5 targets, 39 functions)

- `bazel_proto_library_test`: shard 2's inner Bazel compiles protobuf with 16 parallel C++ jobs.
  It was OOM-killed under the 14G cap in both v0 runs and in a `--test-jobs 2` retry, and passed
  in the two final runs.
- `external_integration_test`: `test_deferred_download_*` hangs on its fifo-gated HTTP server
  until the 900 s timeout. This happened in 3 of 4 runs, plus the retry.
- `build_event_stream_test`: `test_glob_filesystem_operation_cost` sometimes fails. Its large
  failure log then overflows unittest.bash's perl XML writer (`Argument list too long`), and the
  report loses the later test cases (22 of the 38 flaky shell functions).
- `bazel_worker_test#test_worker_restarts_when_worker_runfiles_change`: the worker restarted 1
  time; the test expects 2.
- `bazel_module_test#testReverseDependencyDirection`: `JUST FETCHED: bar` was missing.

`compare` never counts a flaky name as lost.

### Not applicable (20 functions)

By the user's ruling of 2026-12-03 ("It's fine to remove the JVM bound functions"),
`NOT_APPLICABLE` in `scripts/upstream-tests/categories.py` names 20 baseline functions that
cannot pass on a binary without a JVM, each with the line of the test that needs it:
`discard_graph_edges_test` (6), `nonincremental_builds_test` (2) and
`discard_analysis_cache_test` (1) count Java objects with `jmap -histo:live`; `dump_test`'s six
`test_memory_*` read the JVM heap walk of `dump --memory` and
`--experimental_skyframe_memory_dump`; `command_profiler_test`'s alloc and lock profilers are
JVM allocation and monitor profiling; `client_test#test_local_startup_timeout` suspends the
server with a JVM debug agent; `bazel_java_test#test_server_javabase` uses
`--server_javabase`; `remote_repo_contents_cache_test#...testMemoryPressureRestartDuringCachedFetch`
drops state on JVM garbage-collection events.

They stay in the baseline's `passing` list (the oracle passes them). `compare` reports them in
their own class `not-applicable`, like the flaky list: never retained, lost, absent or new, and
out of the denominator, which the totals line states ("2,871 of 2,891 baseline functions
counted; 20 not applicable"). A target all of whose baseline functions are listed leaves the
target denominator (`dump_test`); a target with some of them is retained when its other
baseline functions pass and none of its other functions fails (`PARTLY-NA` line). A listed
name missing from a baseline summary's passing list stops `compare`, `compare check` (against
`oracle-9.3.2-v2.json`) and `summarize`, so the list cannot rot. A listed function that passes
in a result is printed as "listed not applicable but passes" and fails `compare check`.
`summarize` records the list under `not_applicable` and gives per suite `not_applicable` and
`pass_counted` beside `pass`.

## Running it against Blaze

```sh
scripts/upstream-tests/prepare                 # once (and after a pin bump)
scripts/upstream-tests/run --binary <path/to/blaze> --label blaze-<rev>      # ~45 min, all
scripts/upstream-tests/run --binary <blaze> --label blaze-<rev> --file 'bazel_query_test.sh'
scripts/upstream-tests/run --binary <blaze> --label blaze-<rev> --tag requires-network --shard 1/4
scripts/upstream-tests/run --binary <blaze> --label blaze-<rev>-fn --file 'build_event_stream_test.sh' --per-function
scripts/upstream-tests/compare corpus/upstream-tests/oracle-9.3.2.json blaze-<rev>
scripts/upstream-tests/compare check blaze-<rev>      # may this label stand behind a figure?
```

A new baseline (`oracle-9.3.2-v2.json`): three full oracle runs, each `--fresh` into its own
label, each passing `compare check --baseline <label>`, then
`scripts/upstream-tests/summarize <r1> <r2> <r3> --out corpus/upstream-tests/oracle-9.3.2-v2.json`.
`summarize` computes pass and flaky lists from those runs only and records the scripts'
sha256 and the cache mode; it refuses runs measured under different harnesses.

`run help` lists the selection flags: `--suite`, `--file`, `--target`, `--targets-file`, `--tag`,
`--exclude-tag`, `--shard I/N` and `--test-filter`. The test frameworks read `--test-filter`,
not Bazel: unittest.bash splits it on `:` and matches each part as a bash glob against the
whole function name (`test_a:test_b`; `test_a|test_b`, `test_a,test_b` and `test_a$` select
nothing), absltest splits it on whitespace and matches each part against
`__main__.Class.method` (a part without `*` as a substring). `run` checks the filter against
each target's source functions first: a target where it selects nothing is not run (with a
warning), a filter that selects nothing anywhere is refused, and an invocation in which every
shard reports "No tests found" is recorded as `not_found`. (A target's BUILD `args`, as in
`discard_graph_edges_test`, do not matter; unittest.bash's warning about test names in
arguments is harmless.) Results go to
`~/.cache/blaze/upstream-test-results/<label>/results.json`, with one entry per target
(`//pkg:name`) and per function (`//pkg:name#test_fn`, or `#Class.method` for py). Each entry
has a status, duration and log path. Logs are copied under `logs/`. Partial runs into the same
label merge per target (per function in the filtered and per-function modes). `compare` prints retained/lost/absent/new for targets and functions and
exits 1 on any loss.

The binary is copied, so it has to be a single relocatable executable. The tests pass it Bazel's
startup flags (`--output_user_root`, `--install_base`, `--bazelrc`, `--nohome_rc`, ...).

## Files

- `oracle-9.3.2.json`: counts, runs, categories, failing/excluded/vacuous/flaky lists and
  `passing` (211 targets; 2,878 functions grouped per target).
- Producing tools: `scripts/upstream-tests/{prepare,run,compare,summarize,oom-guard}`.
  Categories are in `scripts/upstream-tests/categories.py`.
- Raw results (not committed): `~/.cache/blaze/upstream-test-results/oracle-9.3.2{,-run2,-v0a,-v0b,-v0retry}`.
