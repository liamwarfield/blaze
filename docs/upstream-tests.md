# Bazel's integration tests against Blaze v0.1.0

> **Withdrawn (2026-11-19, audit round 3, `docs/reviews/2026-11-19-audit-3.md`).** The totals
> in this document were measured with harness scripts that had no lock, while other agents ran
> the same scripts. The run recorded another binary's logs for two targets (32 passes that are
> not this binary's) and the shared repo contents cache was deleted under it three times. From
> this run's own evidence: 1,397 of 2,878 functions measured as passing, 34 unmeasured, and at
> least 11 failures caused by the harness (cause family 28, "files vanish from the shared repo
> contents cache", is the harness, not Blaze). Targets: 62 of 211. The cause ranking below is
> still a usable work list; no total from it may be quoted. A fresh full run of the same binary
> under the fixed harness replaces it:
>
> **v0.1.0, label `blaze-v0.1.0-r3`** (2026-11-19 17:24, quiet machine, suite mode, 237 of 237
> targets ran, 2,358 s; binary sha256 `291d6df9…`): **63 of 211 targets and 1,401 of 2,878
> functions** that pass on Bazel pass on Blaze (lost 148 targets and 1,415 functions; 62
> functions absent; flaky-in-base names excluded). Raw: targets 77 pass, 158 fail, 1 build
> failure, 1 timeout. The label `blaze-v0.1.0-r2` was lost to a tool timeout and has no result.
>
> **Code of `e8b79c0`, label `blaze-e8b79c0`** (2026-11-25 09:55, suite mode, 237 of 237 targets
> ran, 2,607 s; binary sha256 `7455128a…`, debug build of the working tree, whose `crates/` are
> those of the commit): **120 of 211 targets and 2,220 of 2,878 functions** (lost 91 targets and
> 585 functions; 73 functions absent). Raw: targets 135 pass, 102 fail. Against the v0.1.0 run:
> 825 functions gained, 3 lost (`aspect_test#test_aspect_in_non_existent_overridden_repo`, a
> panic; two `bazel_worker_with_cgroups_test` functions, which now reach an unported cgroups
> path because workers are on), 6 absent (`bazel_proto_library_test`, whose shard stopped after
> an output overflow). Seven read-only reviewers were reading sources during the run; nothing
> else was building. Largest failure families (`scripts/ut-analysis/families blaze-e8b79c0`;
> first cause only): coverage 122, workers with the hardened sandbox or cgroups about 110,
> functions not measured after a shard's output overflow 65, remote repo contents cache 38, no
> persistent server 35, cquery formatters and config fragments 38, JVM-only `info` keys 23,
> SkyQuery 20, vendor mode 19.
>
> **Commit `5f68157` (checkpoint 35), label `blaze-5f68157`** (2026-11-26 11:17, suite mode, 237
> of 237 targets ran, 2,827 s; binary sha256 `3d7356b8…`, debug build, `crates/` clean at the
> commit; three read-only reviewers were reading sources): **140 of 211 targets and 2,411 of
> 2,878 functions** (lost 71 targets and 411 functions; 56 absent). Against the `e8b79c0` run:
> 196 functions gained, 4 lost, all four the same defect (a coverage hook that stopped every
> build without merged analysis and execution; review finding V1, fixed after this run).
> Largest remaining families: functions not measured after a shard's output overflow 52 (the
> first failure of `build_event_stream_test` needs extra actions), remote repo contents cache
> 38, no persistent server 35, hardened worker sandbox 25, cquery formatters and config
> fragments 38, JVM-only items 44, SkyQuery 20, vendor mode 19, path mapping 14.
>
> **Commit `374c631` (checkpoint 38), label `blaze-374c631`** (2026-11-26 14:33, suite mode, 237
> of 237 targets ran, 3,026 s; binary sha256 `a96a5ec8…`, debug build from a clean checkout of
> the commit; the machine was under the 14-core and 25 GiB limits and other agents were not
> fully idle, so a timeout in this run is weaker evidence than in the earlier ones): **159 of
> 211 targets and 2,619 of 2,878 functions** (lost 52 targets and 223 functions; 36 absent).
> Against the `5f68157` run: 218 functions gained, 5 lost, 1 absent: two TLS functions that
> need a chain of X.509 v1 certificates (declared gap, ruling D16), and three
> `build_without_the_bytes_test` functions that used to retry the build after a lost remote
> input and now stop with "Lost inputs no longer available remotely" (a regression, assigned).
> Largest remaining families: tests that need the persistent server as the default (35, plus
> about 28 worker functions that need a worker kept between commands), functions not measured
> after a shard's output overflow 32, JVM-only items 21, SkyQuery 20, the HTTP cache 13, the
> remote repo contents cache about 20.
>
> **Commit `a673e29` (checkpoint 40), label `blaze-a673e29`** (2026-11-26 17:21, suite mode, 237
> of 237 targets ran, 3,145 s; binary sha256 `53e3431b…`, debug build from a clean checkout of
> the commit; three read-only reviewers reading; builders paused on Cargo): **163 of 211 targets
> and 2,679 of 2,878 functions** (lost 48 targets and 175 functions; 24 absent). Against the
> `374c631` run: 66 functions gained, none lost. What remains, by cause: the persistent server
> as the default, about 70 (35 server tests, about 20 worker functions that need a worker kept
> between commands, credential-cache and incrementality checks); functions not measured after a
> shard's output overflow 22; JVM-only items 21; SkyQuery 20; the rest in groups of four or
> fewer. A daemon-mode run of `ce81d5a` was stopped unfinished and gives no total
> (docs/decisions.md, 2026-11-26 17:00).
>
> **Commit `38cd662` (checkpoint 41) in server mode, label `blaze-38cd662-daemon`** (2026-11-26
> 18:33, suite mode, 237 of 237 targets ran, 3,098 s; binary sha256 `1fd5357d…`, debug build
> from a clean checkout of the commit, run through the wrapper of `scripts/server/ut-wrapper`,
> which sets `BLAZE_SERVER_MODE=daemon`: the persistent server with the kept graph, which is
> not the default yet): **190 of 211 targets and 2,803 of 2,878 functions** (lost 21 targets
> and 49 functions; 26 absent). Against the one-process run of `a673e29`: 132 functions gained,
> 1 lost, 16 absent (12 in `build_event_stream_test`, whose shard stops after
> `test_cached_test_results`; the rest in `bazel_proto_library_test` and `bazel_clean_test`).
> What remains, by cause: functions not measured after a shard's output overflow 25; JVM-only
> items 20; functions that need the graph kept with a remote cache (discarded today by the
> fail-safe ruling) about 10; four TLS functions with X.509 v1 chains (declared gap, D16);
> sixteen single causes. The one-process figure for this commit was not measured.
>
> **Commit `b216603` (checkpoint 43), both modes** (2026-11-26 20:16 to 21:55, suite mode, 237
> of 237 targets each; binary sha256 `f029071c…`, debug build from a clean checkout; builders
> paused on Cargo). **One process per command** (label `blaze-b216603`, 2,869 s): **168 of 211
> targets and 2,729 of 2,878 functions**; against `a673e29`: 52 gained, 2 lost
> (`remote_execution_http_test#test_remote_http_cache_with_missing_cas_referenced_by_ac`,
> `build_without_the_bytes_test#test_remote_cache_eviction_retries_jdeps`), 6 absent.
> **Server mode** (label `blaze-b216603-daemon`, 3,000 s): **190 of 211 targets and 2,774 of
> 2,878 functions**, down from 2,803 at `38cd662`: 41 gained, 22 lost and 44 unmeasured behind
> them. The losses are one defect class in work in progress at this checkpoint (the port of
> merged analysis and execution together with a kept graph): in a server's later commands an
> external repository is not planted in the execroot and the test listener misses a target
> whose build-driver node is cached (`bazel_java_test` and its toolchain variants).
>
> **Commit `8ecc520` (checkpoint 46), both modes** (2026-11-26 23:12 to 2026-11-27 01:10, suite
> mode, 237 of 237 targets each; binary sha256 `238f2559…`, debug build from a clean checkout;
> builders paused on Cargo, but one implementer's randomized test, started before the run, kept
> running beside it). **Server mode** (label `blaze-8ecc520-daemon`, 4,049 s): **190 of 211
> targets and 2,779 of 2,878 functions**; 48 lost, 51 unmeasured. Against `38cd662`: 41 gained,
> 12 lost, 49 unmeasured. New defect: **7 targets timed out** (none in any earlier server-mode
> run) because a command hangs in the server, most often during analysis
> (`bazel_execute_testlog`, `bazel_with_jdk_test`, `disk_cache_test`, `execroot_test`,
> `external_integration_test`, `bazel_worker_multiplexer_test`, `integration:run_test`); the
> unmeasured functions are behind those. **One process per command** (label `blaze-8ecc520`,
> 3,005 s): **169 of 211 targets and 2,715 of 2,878 functions**; against `b216603`: 2 gained, 9
> lost, 7 unmeasured (a suite stop in `build_without_the_bytes_test`). The 9 lost are one
> `unported!` of the port of merged analysis and execution, work in progress at this
> checkpoint (`SkyframeBuildView.analyzeAndExecuteTargets`, conflict checking without
> incrementality tracking: `discard_graph_edges_test`, one function of
> `discard_analysis_cache_test`). Both defects are assigned. Failures by family:
> `~/.cache/blaze/work/root-runs/8ecc520-failures/by-family.tsv` (163 rows) and
> `8ecc520-daemon-failures/by-family.tsv` (99 rows).
>
> **Correction, 2026-11-27 03:00: the server-mode run above was disturbed and its seven
> timeouts are not established as a Blaze defect.** The execution implementer could not
> reproduce the analysis hangs with the same binary (70 clean hand iterations of the
> `disk_cache_test` steps, the seven targets twice, and one whole server-mode run of its own,
> label `skymeld-hang-8ecc-full`: 195 targets and 2,818 functions retained, no analysis hang;
> that run is the implementer's, not a root measurement). During root's run another
> implementer's randomized test ran beside it (server peak 11.8 GiB), and the agents' slice
> was over its `MemoryHigh` often that night, which throttles every process in it. Two of the
> seven are a harness defect instead: the tests' shared, writable repository cache keeps the
> contents the deferred-download tests serve, so later runs get a cache hit and the test
> waits forever on its fifo (`external_integration_test` shards 1 and 15). Server mode at
> `8ecc520` is measured again, undisturbed, at the next checkpoint; until then the best root
> measurement in server mode stays `38cd662` with 2,803.
>
> **Reparse with the committed harness** (2026-12-02, harness commit `e7273db`, audit condition
> F3): both labels were read again from their copied XML and log files. One process per
> command: 2,715 retained, 153 lost, 10 absent (unchanged; 2 names moved from unmeasured to
> failed by timeout, both on the old flaky list). Server mode: 2,779 retained, 57 lost, 42
> absent (before the two reparses 49 lost, 50 absent; 10 names moved). No pass set changed. A
> function that was running when a timeout killed its shard now counts as failed, so the split
> between lost and absent is comparable only between labels read by the same parser.
>
> **New oracle baseline, `corpus/upstream-tests/oracle-9.3.2-v2.json`** (2026-12-02, harness
> commit `e7273db`: a private repository cache per test action; audit conditions F1 to F7 of
> `docs/reviews/2026-11-27-audit-harness-b.md`). Three full oracle runs, 237 targets each,
> nothing else building on the machine:
>
> | Run | Time | Targets pass | Functions pass | Memory note | `compare check --baseline` |
> | --- | --- | ---: | ---: | --- | --- |
> | `oracle-9.3.2-iso-r1` | 13:05 to 13:55 (2,976 s) | 228 (8 fail, 1 timeout) | 2,913 | `high +0`, `oom_kill +0` | exit 0 |
> | `oracle-9.3.2-iso-r2` | 14:40 to 15:27 (2,845 s) | 228 (9 fail) | 2,894 | `high +0`, `oom_kill +0` | exit 0 |
> | `oracle-9.3.2-iso-r3` | 15:56 to 16:44 (2,871 s) | 229 (8 fail) | 2,916 | `high +0`, `oom_kill +0` | exit 0 |
>
> The new baseline holds what passed in all three runs and is not vacuous: **213 targets and
> 2,891 functions** (the first baseline: 211 and 2,878). Flaky by the file's own rule (passed
> in some runs): 2 targets, 25 functions. The first baseline's file is unchanged and stays the
> base of every label measured before 2026-12-02; labels of the two baselines are not
> compared with each other and no trend line joins them.
>
> Names in the first baseline's pass lists and not in the new one, with the cause:
>
> - `//src/test/shell/integration:ui_test` and its function `test_version_nobuild_announce_rc`:
>   **lost to the harness's isolation** (fails in all three runs). The test runs
>   `version --announce_rc` and requires that the output does not match `action`; the private
>   repository cache of a test action lives under `.../test-repo-caches/<stamp>/actions/...`,
>   and the announced `--repository_cache=` option carries that path. Not a property of Bazel;
>   the directory gets another name in the next harness batch, with the next baseline.
> - `external_integration_test#test_flip_flopping`, `#test_integrity_correct`,
>   `#test_query_cached`: flaky now (r1 only). In r1 shard 4, `test_flip_flopping` waited for
>   its own HTTP server until the 900 s timeout (curl: "Received HTTP/0.9 when not allowed" on
>   the port the server had announced, so another process answered there); the two later
>   functions of the shard never started. All three pass in r2 and r3. No download error in
>   the log.
>
> Timeouts under isolation (audit condition C5): one, that shard (r1, shard 4: 900 s; 21 s
> and 22 s in r2 and r3; 31 s and 17 s in the two runs of the first baseline). Shards 1 and
> 15 of the same target, which timed out in both runs of the first baseline (the
> deferred-download tests waiting on a cache hit from the shared cache), take 22 to 29 s now.
>
> Names new in the pass lists (17 functions, 3 targets): the functions the shared cache or
> memory pressure had made flaky before: 10 of `external_integration_test` (among them both
> `test_deferred_download_*`), `bazel_proto_library_test` (4 functions and the target),
> `bazel_module_test` (`testReverseDependencyDirection` and the target), `bazel_worker_test`
> (`test_worker_restarts_when_worker_runfiles_change` and the target), and
> `bazel_coverage_cc_released_test_gcc#test_cc_test_gcov_multiple_headers_instrument_test_target`.
> `build_event_stream_test` stays flaky (r2: `test_glob_filesystem_operation_cost` failed and
> its failure log overflowed the test framework's XML writer; 21 functions of that shard).
>
> **The bridge between the two baselines** (2026-12-03; the binary of `8ecc520`, checkpoint 46,
> once per mode under the committed harness, compared with `oracle-9.3.2-v2.json`; both runs
> pass `compare check`, `high +0`, `oom_kill +0`, nothing else building):
>
> | Mode | First baseline, old harness (reparsed) | New baseline, new harness |
> | --- | --- | --- |
> | One process per command | `blaze-8ecc520`: 169 of 211 targets, 2,715 of 2,878 functions (153 lost, 10 absent) | `blaze-8ecc520-iso` (12:55 to 13:41, 2,742 s): 170 of 213 targets, 2,727 of 2,891 functions (154 lost, 10 absent) |
> | Server mode | `blaze-8ecc520-daemon`: 190 of 211, 2,779 of 2,878 (57 lost, 42 absent; a disturbed run) | `blaze-8ecc520-iso-daemon` (11:12 to 11:59, 2,796 s): 199 of 213, 2,837 of 2,891 (47 lost, 7 absent) |
>
> The same binary; the two columns differ by the harness (a private repository cache per test
> action), the baseline (13 more functions, 2 more targets) and, in server mode, by the
> disturbance of the old run. Figures of labels before 2026-12-02 belong to the left column
> and are not put in one series with later ones.
>
> **Checkpoint 50 and 51 in server mode** (2026-12-03, against `oracle-9.3.2-v2.json`):
>
> | Code | Label | Targets | Functions | `compare check` |
> | --- | --- | ---: | ---: | --- |
> | `9266a37` (checkpoint 50) | `blaze-9266a37-daemon` | 195 of 213 | 2,794 of 2,891 (97 lost) | NOT met (one OOM kill): no figure |
> | `ebfc600` (checkpoint 51) | `blaze-ebfc600-daemon` (16:40 to 17:28, 2,858 s) | **200 of 213** | **2,855 of 2,891** (36 lost, 0 absent) | met; `high +0`, `oom_kill +0` |
>
> Checkpoint 50 crashed in Java builds of a reused server (106 "Server terminated abruptly"
> in 48 logs; a Starlark heap released while two cross-command memos still held its
> functions; docs/decisions.md, 2026-12-03); checkpoint 51 has the fix and no such line in
> any log. Against the bridge run of `8ecc520` in the same mode: 19 functions gained
> (`discard_graph_edges_test` 9, `build_without_the_bytes_test` 7, three others), 1 lost
> (`aspect_test#test_aspect_default_info_files_generated`).
>
> The 36 lost functions of `blaze-ebfc600-daemon`
> (`~/.cache/blaze/work/root-runs/ebfc600-daemon-failures/lost.tsv`), by what they need:
>
> - 9 are porting defects, assigned: the kept graph dropped with a remote or disk cache where
>   Bazel reuses it (6: the declared fail-safe; two of them show as a missing lost-output
>   message and a refetched repository), `--starlark_cpu_profile` writing no file (1), a
>   `dump` after discarded incrementality data (1), the aspect regression (1).
> - 4 are the declared gap of ruling D16 (docs/decisions.md, 2026-11-26): the TLS test
>   servers of `remote_execution_tls_test` and `remote_execution_mtls_test` present X.509 v1
>   certificates, whose chains Blaze refuses to validate; the user can overrule.
> - 23 inspect or drive the JVM and cannot pass on a binary without one as the tests are
>   written: object counts by `jmap` (9: `discard_graph_edges_test` 6, `nonincremental_builds_test`
>   2, `discard_analysis_cache_test` 1), `dump --memory` (6), the JVM command profilers (4),
>   a JVM debug agent blocking the server (`client_test#test_local_startup_timeout`), a JVM
>   thread dump on SIGQUIT (`client_test#test_sigquit`), `--server_javabase`
>   (`bazel_java_test#test_server_javabase`), JVM memory pressure (one function of
>   `remote_repo_contents_cache_test`). Whether these leave the denominator is a decision for
>   the user and the auditor; until then they count as lost.
>
> **Checkpoint 54 in server mode** (`blaze-2a0c6b0-daemon`, binary of `2a0c6b0`, 2026-12-03
> 22:28 to 23:16, 2,829 s, against `oracle-9.3.2-v2.json`; `compare check` met, `high +0`,
> `oom_kill +0`, no "Server terminated abruptly" in any log): **204 of 213 targets, 2,866 of
> 2,891 functions** (25 lost, 0 absent). Against `blaze-ebfc600-daemon`: 11 gained, 0 lost.
> Gained: five of the six that waited on the remote fail-safe (off by default since
> checkpoint 54; `build_without_the_bytes_test` 3, `remote_repo_contents_cache_test` 2),
> `remote_execution_test#test_remote_default_exec_properties_invalidation`, the cpu and wall
> command profilers, `--starlark_cpu_profile`, `dump` after discarded incrementality data,
> the aspect function. The 25 lost, by what they need:
>
> - 4 are the declared gap of ruling D16 (X.509 v1 test certificates), as above.
> - 21 inspect or drive the JVM: object counts by `jmap` (9), `dump --memory` (6), the alloc
>   and lock command profilers (2; refused by Blaze as a declared deviation), the JVM debug
>   agent (`client_test#test_local_startup_timeout`), `--server_javabase`, state drops on
>   minor garbage collections (`testMemoryPressureRestartDuringCachedFetch`), and
>   `client_test#test_sigquit`. The last one is ported as Blaze's own thread dump and still
>   fails in the full run ("Full thread dump" not found in `server/jvm.out`); assigned to the
>   server thread. No other porting defect is among the 25.
>
> **Checkpoint 56 in server mode** (`blaze-2e043e0-daemon`, binary of `2e043e0`, sha256
> d7636a9d…, 2026-12-04 06:20:48 to 07:07:43, 2,814 s, harness of batch C, against
> `oracle-9.3.2-v2.json`; `compare check` met: C2, C3 and NA ok; agents' slice `high +0`,
> `oom_kill +0`; 20,978 `max` events in the subtree's other units, six other units in the jobs
> slice at the start): **210 of 212 counted targets, 2,867 of 2,871 counted functions** (4
> lost, 0 absent, 1 new; 1 target and 20 functions not applicable). The four lost are the
> four of ruling D16 (`remote_execution_tls_test` and `remote_execution_mtls_test`, two
> functions each: X.509 v1 chains). New against the baseline:
> `ui_test#test_version_nobuild_announce_rc` (the oracle's own run fails it; next harness
> batch). Against `blaze-2a0c6b0-daemon` (checkpoint 54): 0 lost, 2 gained
> (`client_test#test_sigquit` and the `ui_test` function). The regression of checkpoint 55 is
> gone: no log holds the `IllegalStateException` of `evaluator.rs`; the one log with a panic is
> `dump_test` (`blaze_runtime/src/commands/dump.rs:152`, the JVM memory functions, which are
> on the not-applicable list). Every partly listed target was checked per shard (condition
> K4): each failing shard holds a failing listed function. Not a clean bill for the engine:
> the review of the deferring lookup at this commit is a STOP (D-1: a crash in 7 of 30 runs
> of the reviewer's probe), which this suite does not reach.
>
> **Checkpoint 55 in server mode: a regression** (`blaze-8a38014-daemon`, binary of `8a38014`,
> 2026-12-04 02:34 to 03:19, the first full run under the harness of batch C; `compare check`
> met: C2, C3 and NA ok; no memory event): **193 of 212 counted targets, 2,828 of 2,871 counted
> functions** (27 lost, 16 absent, 1 new; of 213 and 2,891 in the baseline, 1 target and 20
> functions not applicable). Against `blaze-2a0c6b0-daemon`: 23 lost, 16 absent, 2 gained
> (`client_test#test_sigquit`, and `ui_test#test_version_nobuild_announce_rc`, which the
> renamed cache directory lets pass). Cause of the loss: a crash that the engine's new
> deferring lookup brought. 19 test logs hold `IllegalStateException` at
> `blaze_skyframe/src/evaluator.rs:3459` (a function ended as done while dependencies it had
> registered were still pending), always on a configured target of a toolchain repository
> (targets that fail or are incompatible on this host, reached by toolchain resolution); 3
> more hold a `ClassCastException` in `skyframe_build_view.rs:2088`. The 16 absent are the
> rest of `build_event_stream_test` after its crash. Builds without such toolchains pass,
> which is why the engine's tests and four reuse scenarios did not see it. Assigned to the
> engine's owner and the configuration thread ahead of everything; checkpoint 56 waits for
> it. The 5 that were lost at checkpoint 54 and are not this crash: the 4 of ruling D16
> (still lost) and `test_sigquit` (now passes).
>
> **Checkpoint 54 with one process per command** (`blaze-2a0c6b0`, 2026-12-04 00:01 to 00:46,
> against `oracle-9.3.2-v2.json`; `compare check` met): **173 of 213 targets, 2,748 of 2,891
> functions** (140 lost, 3 absent). Against `blaze-ebfc600`: 4 gained (the cpu and wall
> command profilers, `--starlark_cpu_profile`, the aspect function), 0 lost.
>
> **The not-applicable list** (harness batch C, installed 2026-12-04 after its audit,
> docs/reviews/2026-12-04-audit-harness-c.md; the user's ruling of 2026-12-03): 20 baseline
> functions that inspect or drive the JVM are counted in a class of their own and leave the
> denominator, which becomes 2,871 functions and 212 targets. Three of the 20 are doubtful by
> the audit (`dump_test#test_memory_summary`, `dump_test#test_memory_after_build`,
> `command_profiler_test#test_alloc_profiler_enabled`: their assertions are format-only, yet
> a faithful port cannot pass them; only a Blaze-native substitute could). Recounts of the
> two labels of checkpoint 54 with the installed `compare` (`categories.py` and `compare` of
> the commit that installs batch C). They are recounts of runs made by the previous harness,
> not figures of a run under the installed scripts (audit condition K2):
>
> | Label | Functions, of 2,891 | Functions, of 2,871 counted | Targets, of 213 | Targets, of 212 counted |
> | --- | ---: | ---: | ---: | ---: |
> | `blaze-2a0c6b0-daemon` (server mode) | 2,866 | 2,866 (5 lost: 4 of ruling D16, `test_sigquit`) | 204 | 209 |
> | `blaze-2a0c6b0` (one process) | 2,748 | 2,748 (120 lost, 3 absent) | 173 | 175 |
>
> Every partly listed target of both labels was checked per shard (condition K4): each
> failing shard holds a failing listed function; `compare` prints no warning.
>
> **Checkpoint 51 with one process per command** (`blaze-ebfc600`, 2026-12-03 18:01 to 18:47,
> 2,759 s, against `oracle-9.3.2-v2.json`; `compare check` met, `high +0`, `oom_kill +0`):
> **171 of 213 targets, 2,744 of 2,891 functions** (144 lost, 3 absent). Against the bridge
> run of `8ecc520` in the same mode: 18 gained, 1 lost (the aspect function above, fixed in
> the tree since). Of the 147 functions not retained, 111 pass in server mode: they test
> what only a server that stays up can do (`client_test` 19, the seven worker test targets
> 42, `aquery_test` 5 with `--skyframe_state`, `watchfs_test` 4, and others). The difference
> between the two modes is the mode, not the port; it closes when the server is the default.


First full run of Bazel's own shell and Python integration tests (237 targets) against Blaze,
2026-11-19. The baseline is the pinned real Bazel on the same host
(`corpus/upstream-tests/oracle-9.3.2.json`: 211 targets and 2,878 functions pass there).

## Method

- **Binary.** `~/.cache/blaze/work/v010-blaze`, debug build (`scripts/cargo-capped build -p
  blaze`) from a clean worktree of tag `v0.1.0` = commit `5a4e4a0`. sha256
  `291d6df99d87386f3761edf7f01d65358602ead67273dea0d64e1628f3ee3479`. `/home` had 228 GB free,
  so the private build was allowed. The worktree and its `target/` were removed afterwards.
- **Run.** `scripts/upstream-tests/run --binary ~/.cache/blaze/work/v010-blaze --label
  blaze-v0.1.0 --fresh`: the whole default selection (237 targets, nothing sharded or
  filtered), with the harness defaults (`--test-jobs 6`, `--jobs 8`, `MemoryMax=14G`). Wall
  time 3,301 s. `oom_kill` 0.
- **Load caveat.** Several other agents were compiling Rust on the 16-core machine during the
  run. Every target that hit a timeout was rerun once, as label `blaze-v0.1.0-timeout-rerun`
  (4 targets, 1,056 s). All four timed out again on the same shards and the same functions
  (see [Timeouts](#timeouts)), so none of the timeouts comes from load.
- **Compare.** `scripts/upstream-tests/compare corpus/upstream-tests/oracle-9.3.2.json
  blaze-v0.1.0`. Only names the oracle passes are counted. Names on the oracle's flaky list
  (5 targets, 39 functions) are left out.
- **Classify.** `scripts/ut-analysis/classify corpus/upstream-tests/oracle-9.3.2.json
  blaze-v0.1.0` (new tool) reads each failing function's text. That is its testcase in
  test.xml, its `** <fn> **` section of test.log, or for a function with no result the failing
  shards' logs. It takes the first of these causes:
  1. a `not ported yet: <Class.method>` panic;
  2. another Rust panic;
  3. a crash signal;
  4. the first `ERROR:` line whose normalized text the oracle does not print in the same
     target's logs (runs `oracle-9.3.2` and `oracle-9.3.2-run2`);
  5. a timeout;
  6. the test's own assertion message.

  `scripts/ut-analysis/families blaze-v0.1.0` (new tool) then groups those causes into
  families. It maps the `unported:` causes by class. For the rest it uses rules I wrote after
  reading the logs.
- **Tests' repository cache (harness batch B, 2026-11-27; applies to runs from then on).**
  Upstream CI (`.bazelrc` config `ci-linux`) gives the tests the outer build's own
  `--repository_cache` as `REPOSITORY_CACHE`, writable, for the length of one CI job;
  `testenv.sh` and `test_base.py` write it into the inner bazelrc. The harness used to keep one
  shared, writable tests' cache across runs, so a download a test made stayed for every later
  target and run; `external_integration_test#test_deferred_download_*` then got a cache hit for
  the contents they serve through fifos and hung. Now every test action runs through
  `--run_under=~/.cache/blaze/upstream-tests/run-under/repository-cache`, which gives it a
  private reflink copy (btrfs; 0.05 s warm for 701 entries, no data copied) of the outer
  cache's downloads, with an empty repo contents cache. The run's snapshot of those
  downloads is read-only; each copy is made writable as it is created (`cp
  --no-preserve=mode`, no extra cost). It runs the test by the same path and
  arguments `test-setup.sh` uses, as its own child (so the test's parent, process group leader
  and `SHLVL` differ), traps the timeout's SIGTERM so the test's own handler finishes as
  without it, and deletes the copy afterwards. Nothing a test writes reaches another shard,
  target or run.
  This is stricter than CI, where shards and targets of one job share the cache. The outer
  cache held 1,479 entries (7.4 GB) that tests had written into it on 2026-11-18 during the
  baseline runs; `prepare clean-cache` showed the outer build uses only the other 701, which
  are exactly the downloads `prepare` made. The 1,479 and the old shared tests' cache (8,662
  entries, 12 GB, plus a 1.3 GB repo contents cache) were deleted; the list is
  `~/.cache/blaze/upstream-tests/clean-cache-20261127T030603.txt`. The oracle baseline
  `corpus/upstream-tests/oracle-9.3.2.json` was recorded with those entries present and has not
  been re-measured.
- **Functions after an XML writer overflow** (harness problem 3). `run rerun-unmeasured
  --label <suite label> --binary <same binary>` reruns, one invocation each
  (`--test_filter=<fn>`, sharding off, unmodified test), exactly the functions that never ran
  because unittest.bash's XML writer overflowed in their shard. The results go to
  results.json `"rerun"`, never into the suite figures; `compare` prints them on their own
  line, as the audit-3 ruling on per-function results requires. A function rerun again keeps
  every attempt; its status stays the first attempt's.
- **Checks before a figure** (audit of batch B, C2 and C3). `compare check <label>` prints
  whether a label has no pass taken from test.log and exactly one complete, OOM-free run with
  the per-action cache, no wrapper error, a wrapper call per test attempt and the committed
  scripts' sha256; `--baseline` also requires `high +0` and `oom_kill +0` in the memory note.
  `summarize` refuses runs measured under different harnesses and records the scripts' sha256
  and the cache mode in the baseline file.
- **Disturbance note.** Each run writes `memory-slice-<stamp>.json` (the agents' slice
  `memory.events` at start and end, and the other units in the jobs slice at the start) and
  prints the difference on its final line. `high` (the slice over its `MemoryHigh`) is the
  signal; `max` and `oom_kill` count the whole subtree, other agents' units at their own
  `MemoryMax` and the run's own unit included (`memory.events.local` is kept too).
- **First cause only.** A function is counted under the first cause in its log. Fixing that
  cause can expose a later one, so a family's count is an upper bound on the passes it can
  give.

## Totals

Oracle-passing names only, flaky names excluded.

| | Targets: oracle | Targets: Blaze | Functions: oracle | Functions: Blaze |
| --- | ---: | ---: | ---: | ---: |
| shell | 184 | 56 | 2,515 | 1,242 (+7) |
| py | 27 | 6 | 363 | 180 |
| **total** | **211** | **62** | **2,878** | **1,422 (+7)** |

| Directory | Targets: oracle | Targets: Blaze | Functions: oracle | Functions: Blaze |
| --- | ---: | ---: | ---: | ---: |
| `src/test/py/bazel` | 27 | 6 | 363 | 180 |
| `src/test/shell` | 3 | 3 | 6 | 6 |
| `src/test/shell/bazel` | 96 | 35 | 1,147 | 595 |
| `src/test/shell/bazel/remote` | 9 | 1 | 210 | 112 |
| `src/test/shell/integration` | 76 | 17 | 1,152 | 529 (+7) |

- `compare`: targets retained 62, lost 148, absent 1. Functions retained 1,422, lost 1,377,
  absent 79.
- **+7:** seven `ui_test` functions print `PASSED` in test.log, but their shard's test.xml is
  not well-formed, so `run` drops them (see [Harness problems](#harness-problems)). Counting
  them gives 1,429 functions. 1,449 oracle-passing functions do not pass.
- **Raw run totals** (all 237 targets, before the oracle filter): targets 76 pass (14 of them
  vacuous), 159 fail, 1 timeout, 1 `not_run` (in fact a build failure). Functions 1,426 pass,
  1,388 fail, 3 skip. Four of the passes are names that are flaky on the oracle.

## Causes, ranked

The first cause of each of the 1,449 failing functions, grouped into 81 families. "MF" names the
section of `docs/missing-features.md` that lists the gap. **NEW** means the file does not have
it. Example names drop the package. The Java column gives the class at the pin
(`src/main/java/com/google/devtools/build/lib/...`) where Blaze stops, or the behaviour that
differs.

| # | Family | Functions | Targets | Examples | Java class / behaviour | MF |
| ---: | --- | ---: | ---: | --- | --- | --- |
| 1 | Java rules | 395 | 43 | `bazel_module_test#BazelModuleTest.testHttpJar`, `tags_propagation_native_test#test_java_library_tags_propagated`, `test_test#test_process_spawned_by_test_doesnt_block_test_from_completing` | `java_common_internal_do_not_use.expand_java_opts` (`starlarkbuildapi/java/JavaCommonApi.java:693`, `rules/java/JavaStarlarkCommon`) is the first `java_common` built-in that `rules_java` calls. Worker tests fail here too, because their worker is a `java_binary`. | Analysis: Java |
| 2 | `run` command | 175 | 36 | `bazel_external_repository_test#…testNewLocalRepositoryNoticesFileChangeInRepoRoot`, `bazel_java_test_jdk21_toolchain_head#test_auto_bazel_repository`, `ui_test#test_bazel_run_error_visible` | `runtime/commands/RunCommand.exec` | Commands |
| 3 | `coverage` command | 124 | 18 | `bazel_coverage_cc_head_test_gcc#test_cc_test_gcov_multiple_headers`, `bazel_coverage_java_jdk21_toolchain_head_test#test_branch_in_switch_coverage`, `sandboxing_test#test_write_non_hermetic_tmp` | `runtime/commands/CoverageCommand.exec` | Commands; Analysis: Coverage |
| 4 | Collateral: suite stopped after an XML writer overflow | 51 | 2 | `remote_build_event_uploader_test#test_upload_all_combined_cache`, `build_event_stream_test#test_command_whitelisting`, `build_event_stream_test#test_workspace_status` | These functions never ran. An earlier function failed with a very large log (`remote_build_event_uploader_test#test_upload_all_alias_action`: `--profile` not uploaded; `build_event_stream_test`: `test_glob_filesystem_operation_cost`, `test_action_timing_details`). unittest.bash's perl XML writer then failed with `Argument list too long`, and the suite stopped. The oracle hits the same flaw in this target (README: flaky). | (harness) |
| 5 | `fetch` command | 43 | 10 | `bazel_fetch_test#BazelFetchTest.testFetchAll`, `bazel_repository_cache_test#test_starlark_download_and_extract_fail_without_cache`, `starlark_repository_test#test_timeout_tunable` | `bazel/commands/FetchCommand.exec` | Commands |
| 6 | Remote repo contents cache | 38 | 1 | `remote_repo_contents_cache_test#…testAccessFromOtherRepo_read`, `…testNotCachedWhenRecordedInputsChange_staticDep`, `…testUseSourceDirectoryWithSymlinksInBuildRule_actionDoesNotUseCache` | `remote/RemoteRepoContentsCacheImpl` | Remote |
| 7 | Text formats (`--build_event_text_file`, `--output=textproto`) | 38 | 14 | `build_without_the_bytes_test#test_bytestream_uri_prefix`, `bazel_worker_test#test_worker_metrics_collection`, `target_compatible_with_test#test_success_on_incompatible_top_level_target_with_skipping` | `buildeventstream/transports/TextFormatFileTransport` (protobuf TextFormat); 1 is cquery `--output=textproto` | Reporting (BEP text file) |
| 8 | No persistent server | 36 | 15 | `build_without_the_bytes_test#test_downloads_toplevel`, `client_test#test_no_server_restart_if_options_order_changes`, `startup_options_test#test_different_startup_options` | These are the tests' own assertions. Server pid changes between commands (`client_test`, `bazel_server_mode_test`, `discard_analysis_cache_test`). No `server needs to be killed` restart warnings. No lock-wait messages (`--noblock_for_lock`). `1 action cache hit` where Bazel has an in-memory hit (`bazel_spawnstats_test`, `build_without_the_bytes_test`, `remote_execution_test`). Rules re-analysed (`my_rule is being analyzed`). External files always re-checked (`check_external_files_test`, `external_correctness_test`). Repo re-fetched on an unrelated env change. | Server and client |
| 9 | `mod` subcommands | 26 | 4 | `bazel_module_test#…testDefaultModuleMirrors`, `mod_command_test#ModCommandTest.testModTidyWithIncludes`, `repo_contents_cache_test#…testCachedRepoWithSymlinks` | `bazel/commands/ModCommand.execInternal` (`show_repo`), `ModCommand.runTidy` | Commands (`mod`) |
| 10 | cquery output formatters | 25 | 4 | `options_test#…testCommonPseudoCommand_unsupportedOptionValue`, `configured_query_test#test_starlark_output_invalid_expression`, `target_compatible_with_test#test_cquery_with_starlark_formatting` | `query2/cquery/StarlarkOutputFormatterCallback.start` (18), `TransitionsOutputFormatterCallback.start` (6), `FilesOutputFormatterCallback.start` (1) | Commands (`cquery`) |
| 11 | Curses progress bar / terminal UI | 22 | 8 | `build_without_the_bytes_test#test_download_top_level_remote_execution_after_local_fetches_inputs`, `progress_reporting_test#test_seemingly_too_many_total_actions_due_to_change_pruning`, `ui_test#test_terminal_title` | `runtime/UiStateTracker.writeProgressBar` (17); `--terminal_columns`, cursor codes and terminal title (5) | Reporting (`--curses=yes`) |
| 12 | Project files | 22 | 2 | `flags_scoping_integration_tests#test_flags_scoping_remove_out_of_scope_flags`, `flagset_test#test_partial_project_builds_fail_with_multiple_conflicting_default_configs`, `flagset_test#test_spaceDelimited_andNegativeBooleanflags_succeed` | `Project.getProjectFiles`, `BuildOptionsScopeFunction.findProjectFiles` (`skyframe/ProjectFunction`) | Loading (PROJECT.scl) |
| 13 | Autoloads | 22 | 1 | `incompatible_autoload_externally_test#test_bad_flag_value`, `#test_removed_rule_loaded`, `#test_whole_repo_flag` | `packages/AutoloadSymbols.<init>` with a non-default `--incompatible_autoload_externally` | Loading |
| 14 | SkyQuery | 20 | 3 | `bazel_external_repository_test#…testUniverseScopeWithBazelIgnoreInExternalRepo`, `bazel_query_test#test_starlark_glob_symlink_source_not_included_in_rbuildfiles`, `bazel_query_test#test_universe_scope_with_without_star` | `query2/SkyQueryEnvironment` (`--universe_scope`, `rbuildfiles`) | Commands (`query`) |
| 15 | Toolchain resolution debug | 20 | 8 | `bazel_java_test#test_target_exec_properties_java`, `toolchain_test#test_exec_platform_order_with_mandatory_toolchains`, `toolchain_test#test_toolchain_debug_messages_target` | `skyframe/toolchains/ToolchainResolutionDebugPrinter.create` | Analysis |
| 16 | Platform mappings / platform-based flags | 20 | 2 | `platform_based_flags_test#test_cache_invalidation`, `#test_transition_ignores_mapping`, `platform_mapping_test#test_transition_platform_mapping` | `skyframe/config/PlatformMappingFunction.parse`, `ParsedFlagsValue.Key.create` | Analysis |
| 17 | `info` without a key / JVM keys | 19 | 10 | `bazel_lockfile_test#…testFactsInReproducibleExtension`, `client_test#test_shutdown_different_options`, `watchfs_test#test_special_chars` | `runtime/commands/info/CommittedHeapSizeInfoItem.get`, `UsedHeapSizeAfterGcInfoItem.get`. Plain `bazel info` reaches the heap items. | Commands (`info`) |
| 18 | FailureDetail for non-loading package errors | 18 | 5 | `bazel_lockfile_test#…testAddModuleToRegistryWithLockfileInRefreshMode`, `bazel_yanked_versions_test#…testContainingYankedDepFails`, `starlark_configurations_test#test_invalid_mnemonic_from_transition_top_level` | `util/DetailedExitCode` / `FailureDetail` of category `ExternalRepository` (17) and `INVALID_OUTPUT_DIRECTORY_MNEMONIC` (1). Blaze site: `crates/blaze_query/src/compat/failure_details.rs:25`. The Bzlmod resolution errors in these tests (yanked version, lockfile mismatch, override errors) panic instead of printing their error. | **NEW** |
| 19 | Remote flags not yet wired | 18 | 4 | `build_without_the_bytes_test#test_bazel_run_with_minimal`, `remote_downloader_test#test_remote_downloader_http_archive`, `path_mapping_test#test_path_stripping_singleplex_worker` | `RemoteModule.beforeCommand` for `--remote_executor`, `--disk_cache` or `--experimental_remote_downloader` on commands other than build/test, or with workers | Remote |
| 20 | `vendor` | 17 | 1 | `bazel_vendor_test#…testBasicVendorTarget`, `#…testVendorConflictRegistryFile`, `#…testVendoringMultipleTimes` | `bazel/bzlmod/VendorManager`, `VendorCommand.exec` | Commands; Repositories |
| 21 | aquery proto output | 16 | 2 | `aquery_test#test_aquery_aspect_on_aspect`, `aquery_test#test_aquery_single_aspect`, `bazel_aquery_test#test_unresolved_symlinks` | `skyframe/actiongraph/v2/StreamedConsumingOutputHandler`: `aquery --output=proto|textproto|streamed_proto`. Only `jsonproto` works. | **NEW** (MF lists only `--skyframe_state` and the dump) |
| 22 | `--test_output=streamed` | 14 | 5 | `bazel_sandboxing_test#test_sandbox_expands_tree_artifacts_in_runfiles_tree`, `test_test#test_interrupt_streamed_output_local`, `ui_test#test_streamed` | `analysis/test/TestStrategy.createStreamedTestOutput` | Execution |
| 23 | JVM-only behaviour | 14 | 6 | `command_profiler_test#test_alloc_profiler_enabled`, `discard_graph_edges_test#test_aspects_with_no_actions_deleted_if_not_top_level`, `server_logging_test#test_log_file_uses_single_line_formatter` | The tests attach `jmap` to the server pid, expect a `Full thread dump` on SIGQUIT, expect `java.log` in JUL single-line format, use `--server_javabase`, or use `--experimental_command_profile` (JFR). `dump_test#test_memory_after_build` (`dump --memory`; `dump` is not ported, MF) is counted here. | **NEW**: needs a ruling (port an equivalent, or accept as a JVM-only exclusion) |
| 24 | `cquery --show_config_fragments` | 14 | 1 | `configured_query_test#test_direct_alias_requirements`, `#test_show_direct_config_fragments`, `#test_show_transitive_config_fragments_through_output_file` | `analysis/RequiredFragmentsUtil.getRuleRequiredFragmentsIfEnabled` | Commands (`cquery`) |
| 25 | HTTP remote cache | 13 | 3 | `bazel_remote_cache_decompression_test#…testDecompressionWorks`, `remote_execution_http_test#test_remote_http_cache_flag`, `remote_execution_test#test_async_upload_works_for_flaky_tests` | `RemoteModule.createCredentials`, `remote/http/HttpCacheClient` | Remote |
| 26 | `unused_inputs_list` | 12 | 5 | `build_without_the_bytes_test#test_remote_download_toplevel_with_non_toplevel_unused_inputs_list`, `starlark_dependency_pruning_test#test_dependency_pruning_scenario`, `starlark_dependency_pruning_test#test_used_shutdown` | Panic `IllegalStateException: Not an input-discovering action` in `crates/blaze_exec/src/actions/action_execution.rs`. Bazel discovers inputs for a Starlark action that has `unused_inputs_list`. | Execution (MF says 4 tests; it is 12) |
| 27 | Sibling repository layout | 12 | 5 | `bazel_test_test#test_run_from_external_repo_sibling_repository_layout`, `cc_integration_test#test_sibling_repository_layout_include_external_repo_output`, `bazel_worker_test#test_compiles_hello_library_using_persistent_javac_sibling_layout` | `--experimental_sibling_repository_layout`: a main-repo package under `external/` is not staged (`cc1plus: fatal error: external/a/a.cc: No such file`), and `../bazel_tools/tools/genrule/genrule-setup.sh` is missing in genrules. Java: `actions/ArtifactRoot`, `cmdline/RepositoryName` (exec paths), `buildtool/SymlinkForest`. | **NEW** |
| 28 | Repo contents cache entries vanish under concurrent processes | 11 | 6 | `java_integration_test#test_building_deploy_jar_dependent_on_deploy_jar`, `runfiles_test#test_foo_runfiles`, `stub_finds_runfiles_test#test_javatest` | Files inside cached external repos (`rules_python+`, `rules_cc+`, `remote_java_tools`) are missing mid-build: `(No such file or directory)`, `BUILD file not found`, `error moving repo @@rules_kotlin+ into the repo contents cache: …/contents/_trash/<uuid>`. All test processes share one repo contents cache under `$REPOSITORY_CACHE`, as in upstream CI. The oracle passes these with the same sharing. Plausible cause: one Blaze process moves or deletes shared cache entries that another live process is still reading. Not yet reproduced in isolation. | **NEW** |
| 29 | Native aspects | 11 | 3 | `configured_query_test#test_invalid_select_no_crash`, `validation_actions_test#test_slow_failing_validation_action_fails_multiple_tests`, `validation_actions_test#test_validation_actions_with_validation_aspect` | `ConfiguredRuleClassProvider.getNativeAspectClassMap` (`ValidateTarget`) | Analysis |
| 30 | Credential helpers | 10 | 3 | `bzlmod_credentials_test#…testCredentialsFromHelper`, `starlark_repository_test#test_auth_from_credential_helper_overrides_starlark`, `starlark_repository_test#test_http_archive_credential_helper_overrides_netrc` | `authandtls/credentialhelper/CredentialHelperProvider` (`GoogleAuthUtils.newCredentialHelperProvider`) | Remote; Repositories |

Families 31 to 81 (functions; MF or **NEW**):

| Functions | Families |
| ---: | --- |
| 10 | C++ compile action templates for tree artifacts, `CcStarlarkInternal.createCppCompileActionTemplate` (MF) |
| 9 | Build event stream for `fetch`/`run`, `BuildEventServiceModule.beforeCommand` (MF); `aquery --skyframe_state` and the dump after a build (MF); Starlark error texts (MF lists "some error texts"; detail below) |
| 8 | `genquery`, `RuleConfiguredTargetFactory.create` (MF) |
| 7 | Path mapping, `StrippingPathMapper.tryCreate` (MF); **NEW** `--modify_execution_info`, `BuildConfigurationValue.modifyExecutionInfo`/`modifiedExecutionInfo`; `dump` (MF); `testing.analysis_test`, `AnalysisTestActionBuilder`, `AnalysisTestTransition` (MF) |
| 6 | `--profile` / `command.profile.gz` missing: `profile_test`, `watchfs_test`, `loading_phase_tests#test_starlark_cpu_profile` (MF) |
| 5 | `help <command>` and `help startup_options`, `BlazeCommandUtils.getUsage`/`expandHelpTopic` (MF); `query --output=graph` and `minrank`, `BlazeQueryEnvironment` Digraph (MF); `query --output=xml` (MF); **NEW** progress messages not printed (`currently loading: <pkg>`, `Executing genrule …; Ns local`, `Loading … packages`). Tests that poll for them wait until their timeout (`sandboxing_test` ×2, `ui_test#test_interleaved_errors_and_progress`). MF lists only the curses bar. **NEW** small items, 1 each: negative `Duration.ofSeconds`, `SkyframeExecutor.getEffectiveStarlarkSemantics` (builtins injection), `TestXmlOutputParser.parseXmlIntoTestResult`, `TopLevelArtifactHelper.getFilesToBuild` for aspect files, `--experimental_exec_config` outside `@_builtins` |
| 4 | **NEW** TLS: rustls rejects the tests' X.509 v1 certificates (`invalid peer certificate: UnsupportedCertVersion`; `remote_execution_tls_test`, `remote_execution_mtls_test`); exclusive tests (MF); **NEW** `query buildfiles()`/`loadfiles()`, `query2/compat/FakeLoadTarget.<init>`; `command.log` (MF); **NEW** spawn-strategy debug lines (`DefaultStrategyImplementations: …`, per-platform `allowed strategies`) missing from `execution_strategies_test` output |
| 3 | **NEW** `--nofetch` not honoured (`fetching is disabled` missing; `starlark_git_repository_test#test_git_repository_and_nofetch` builds); `shadowed_action` (MF) |
| 2 | **NEW** sparse files in tar archives not extracted (`starlark_repository_test#test_sparse_tar`, `bazel_external_repository_test#…testNewHttpTarWithSparseFile`); **NEW** lockfile behaviour (`bazel_lockfile_test#…testInvalidLockfile`, `#…testLockfileRecreationUsesPreviousBuildResults`); include scanning (MF); **NEW** `--unix_digest_hash_attribute_name`, `UnixFileSystem.getFastDigest`; `extra_action` (MF); **NEW** cycle reporters other than the target cycle reporter (`CyclesReporter.maybeReportCycle`, `SkyframeErrorProcessor` cycle in execution); `--query_file` (MF); **NEW** sandbox reuse stashes (`sandboxing_test#test_sandbox_reuse_stashes_sandbox*`); `config` (MF); `canonicalize-flags` (MF) |
| 1 | `help completion` (`HelpCommand.emitCompletionHelp`; `//scripts:bash_completion` runs it at build time, so `external_repo_completion_test` fails to build) (MF); action rewinding (MF); scrubbing (MF); remote worker did not start (`remote_execution_test#test_create_tree_artifact_outputs_remote_cache`; unclear, possibly environment); **NEW** exit code 36 instead of 2 for a repo contents cache inside the main repo; **NEW** `rules_cc` building itself (`cc_libc_top_alias`: advertised provider not returned); `license` (MF); **NEW** `BuildInfoFileWriteAction.execute` (C++ workspace status); **NEW** cc `--experimental_save_feature_state`; disk cache GC (MF); **NEW** `@repo//...` descends into a `bazel-repo` convenience symlink inside the external repo (`external_integration_test#test_integrity_correct`); Wasm (MF); **NEW** `repository_ctx.which`/`execute` (`starlark_repository_test#test_starlark_repository_which_and_execute`); `--build_event_publish_all_actions` (MF); BES upload (MF); **NEW** cquery `config(<target>, <config hash>)`: `Unknown configuration ID`; **NEW** undeclared inclusion after `--discard_analysis_cache` with an external repo package root (skymeld); dynamic execution (MF); implicit outputs by callback (MF) |

### Starlark error texts (9 functions, 5 targets)

starlark-rust's messages differ from Java Starlark's, and the tests match the Java text:

| Blaze prints | Bazel prints (the test's expectation) |
| --- | --- |
| ``Variable `invalidsyntax` not found`` | `name 'invalidsyntax' is not defined` |
| ``Key `True` was not found`` | `key True not found in dictionary` |
| `'struct' value has no field or method 'aar_import'` | `no native function or rule 'aar_import'` |
| `got select for 'implicit outputs of the rule class', want dict` | `got … 'select', want 'dict, NoneType, or function'` |
| `Multiple entries with same key: p=p_v1 and p=p_v2` (a Guava text) | the top-level aspect parameter error |

MF has only "Error locations and some error texts", so this is partly new: the cause is in the
interpreter's error messages, not in the port.

## Causes not in docs/missing-features.md

Ranked by blocked functions. These are the most useful findings of this run.

1. **FailureDetail for non-loading package errors** (18). `DetailedExitCode` of category
   `ExternalRepository` (and `INVALID_OUTPUT_DIRECTORY_MNEMONIC`) panics. The Bzlmod
   resolution errors in these tests panic instead of printing their error.
2. **aquery `--output=proto|textproto|streamed_proto`** (16). `StreamedConsumingOutputHandler`.
3. **JVM-only behaviour** (14). These tests can only pass with JVM features or Blaze
   equivalents of them. They need a decision.
4. **Sibling repository layout** (12). `--experimental_sibling_repository_layout` exec paths
   and staging.
5. **Repo contents cache under concurrent processes** (11, plausible). Entries vanish while
   another process uses them. Needs a focused reproduction (two Blaze processes, one shared
   `--repo_contents_cache`).
6. **`unused_inputs_list` blocks 12, not 4.** MF has this item but undercounts it.
7. **Starlark error texts from starlark-rust** (9). MF lists error texts only in general.
8. **`--modify_execution_info`** (7).
9. **Progress messages not printed** (5, plus every hang in [Timeouts](#timeouts)). This is
   not the curses bar. The plain `currently loading:` and `Executing …; Ns` lines are missing.
10. **TLS with X.509 v1 certificates** (4). rustls `UnsupportedCertVersion`. Java accepts
    them.
11. **`query buildfiles`/`loadfiles`, `FakeLoadTarget`** (4).
12. **Spawn-strategy debug log lines** (4).
13. **`--nofetch`** (3).
14. Two functions each: sparse tar entries; lockfile behaviour (2 cases); xattr digests;
    cycle reporters; sandbox reuse stashes.
15. One function each: repo contents cache inside the main repo gives exit code 36 (Bazel:
    2); `rules_cc` builds itself (advertised provider); `BuildInfoFileWriteAction`; cc feature
    state; `@repo//...` following a convenience symlink; `repository_ctx.which`/`execute`;
    cquery `config()` with a hash; undeclared inclusion after discarding the analysis cache;
    negative `Duration.ofSeconds`; `getEffectiveStarlarkSemantics`; `TestXmlOutputParser`;
    aspect files to build; `--experimental_exec_config`.
16. **An `unported!` panic on a worker thread hangs the process.** It does not exit.
    `client_sigint_test` (both functions): `UiStateTracker.writeProgressBar` panicked on
    thread `skyframe-evaluator` and the client hung until the 300 s timeout. "Fails loudly"
    does not hold off the main thread.

## Timeouts

| Target | Run 1 | Rerun | Hanging function and why |
| --- | --- | --- | --- |
| `integration:client_sigint_test` | timeout (shard 1) | timeout | `test_sigint_batch_mode`: `unported!(UiStateTracker.writeProgressBar)` on a `skyframe-evaluator` thread. The process does not exit. |
| `integration:sandboxing_test` | fail, shards 3 and 4 timeout | same | `test_succeed_when_executor_not_initialized_with_*` poll for `currently loading: pkg`, which Blaze never prints. `test_sandbox_reuse_stashes_sandbox` follows in the same shard. |
| `integration:ui_test` | fail, shard 8 timeout | same | `test_interleaved_errors_and_progress` polls for `Executing genrule //foo:sleep`, which is never printed. Teardown then waits on the output base lock. |
| `bazel:external_integration_test` | fail, shards 1 and 15 timeout | same | `test_deferred_download_*`: the oracle hangs here too (README: flaky). The rerun lost one more function, `test_repository_cache` (pass in run 1, fail in the rerun; flaky). |

Rerun totals for the 4 targets: functions 99 pass, 25 fail (run 1: 100 pass, 24 fail).

## Fully passing targets (62)

Targets the oracle passes that pass in full on Blaze:

`py/bazel:action_temp_test` `py/bazel:bazel_clean_test` `py/bazel:bazel_tools_proto_test`
`py/bazel:cc_import_test` `py/bazel:genrule_test` `py/bazel:query_test`
`shell/bazel/remote:remote_execution_sandboxing_test` `shell/bazel:archive_contents_test`
`shell/bazel:bazel_coverage_cc_head_test_llvm` `shell/bazel:bazel_coverage_cc_released_test_llvm`
`shell/bazel:bazel_docgen_test` `shell/bazel:bazel_execute_testlog`
`shell/bazel:bazel_hermetic_sandboxing_test` `shell/bazel:bazel_java_tools_dist_test`
`shell/bazel:bazel_layering_check_test` `shell/bazel:bazel_localtest_test`
`shell/bazel:bazel_package_loader_test` `shell/bazel:bazel_permissions_test`
`shell/bazel:bazel_sandboxing_cpp_test` `shell/bazel:bazel_strategy_test`
`shell/bazel:bazel_thinlto_obj_dir_test` `shell/bazel:bazel_thinlto_test` `shell/bazel:bazel_tools_test`
`shell/bazel:bazel_wrapper_test` `shell/bazel:build_files_test` `shell/bazel:cc_flags_supplier_test`
`shell/bazel:embedded_tools_deps_test` `shell/bazel:external_patching_test`
`shell/bazel:external_starlark_execute_test` `shell/bazel:external_starlark_load_test`
`shell/bazel:generate_xml_test` `shell/bazel:help_test` `shell/bazel:location_test`
`shell/bazel:new_local_repo_test` `shell/bazel:platforms_test` `shell/bazel:repository_abort_test`
`shell/bazel:resource_compiler_toolchain_test` `shell/bazel:rule_test_test` `shell/bazel:srcs_test`
`shell/bazel:starlark_rule_test` `shell/bazel:tags_propagation_starlark_test`
`shell/bazel:windows_arg_esc_test` `shell/integration:analysis_phase_options_test`
`shell/integration:bash_runfiles_v1_test` `shell/integration:bazel_javabase_test`
`shell/integration:bazel_testjobs_test` `shell/integration:cpp_test`
`shell/integration:force_delete_output_test` `shell/integration:implicit_dependency_reporting_test`
`shell/integration:linux_sandbox_network_test` `shell/integration:linux_sandbox_test`
`shell/integration:loading_phase_posix_tests` `shell/integration:prelude_test`
`shell/integration:process_wrapper_test` `shell/integration:stamping_test`
`shell/integration:starlark_flag_test` `shell/integration:target_pattern_file_test`
`shell/integration:toolchain_transition_test` `shell/integration:unicode_test`
`shell:bashunit_test` `shell:shell_utils_symlinks_test` `shell:shell_utils_test`

(`bazel_coverage_cc_*_llvm` pass because they skip themselves when clang is missing, on the
oracle too.)

## Harness problems

Status after harness batch B (2026-11-27, `docs/reviews/2026-11-27-harness-batch-b.md`).

1. **Build failures recorded as `not_run`.** Fixed in audit-3 batch A (2026-11-19): `run` reads
   a BEP `failureDetail` without `success: false` (proto3 leaves the default out) as
   `build_fail`, and `compare` counts its functions as lost, not absent.
   `external_repo_completion_test` was the case.
2. **Functions missing from test.xml.** Batch A read test.xml after removing the characters
   XML 1.0 forbids (ANSI escapes: `rc_options_test`, `ui_test` shards 2, 6, 9). Batch B: when
   the XML is not the framework's finished report (it does not parse, unittest.bash's XML
   writer overflowed, the test was killed, or Bazel wrote a stand-in), the functions it lacks
   are read from test.log with `"source": "log"`, only from the framework's own lines at
   function boundaries: the outer `** <fn> ****` start lines (outside `-- Test log:` dumps,
   and in the order unittest.bash runs that shard), the coloured `PASSED: <fn>` line closing
   the function's segment, and absltest's `[ RUN ]`/`[ OK ]`. Any `FAILED` line for a name
   wins; anything ambiguous is left unmeasured, never passed. Only names the target's sources
   define count. By root's ruling (2026-11-27), the framework's `<fn> FAILED: terminated by
   signal` line in a function's own segment (outside dumps) records that function as failed,
   cause `timeout`: it was running when the timeout killed the shard, so it ran and did not
   pass. A `fail()` line there records a failure too. Functions of that shard that never
   started stay unmeasured. At `8ecc520` the XML-writer rule moved 3 names (suite) and 2
   (server mode) from absent to lost. The timeout rule moves 2 more in suite mode and 10 in
   server mode (8 of them in the baseline's pass list; the other 2 are the deferred-download
   functions, on its flaky list), and 2 in each oracle baseline label (the same two flaky
   functions). No name moves into or out of a pass list.
3. **unittest.bash's XML writer overflows.** When one function's log is very large, the perl
   writer fails with `Argument list too long` and the suite stops. This is an upstream flaw,
   and the oracle hits it too, so the suite count keeps those functions unmeasured. At
   `8ecc520`: `build_event_stream_test` shard 1 (21 functions), `build_without_the_bytes_test`
   shard 5 (7), and in suite mode `watchfs_test` (3). `run rerun-unmeasured` measures them
   apart (Method).
4. `--dry-run` writes nothing (fixed in batch A; checked again in batch B, also for
   `rerun-unmeasured --dry-run`).
5. **Shared, writable tests' repository cache.** Fixed in batch B (Method). Until then a
   download a test made stayed for later targets and runs. `external_integration_test` passed
   only in the first oracle baseline run (`oracle-9.3.2-v0a`, 2026-11-18 00:29, which wrote the
   APPLE and BANANA entries at 00:49:57); shards 1 and 15 timed out in the three later
   baseline runs and in the Blaze runs since, on both binaries. So the baseline counts the
   target and those shards' functions as flaky or not passing, not as Blaze's losses.

## Raw results

- Run: `~/.cache/blaze/upstream-test-results/blaze-v0.1.0/` (`results.json`, `logs/`,
  `outer-20261119T113553.log`, `bep-20261119T113553.json`, `memory-events-*.txt`).
- Timeout rerun: `~/.cache/blaze/upstream-test-results/blaze-v0.1.0-timeout-rerun/`.
- Classification: `causes.json` and `causes.txt` (per function: first cause, detail; 169 raw
  causes) and `families.json` and `families.txt` (81 families), all in the run directory.
- Tools: `scripts/ut-analysis/classify`, `scripts/ut-analysis/families` (new; `help`
  prints usage).
- Binary: `~/.cache/blaze/work/v010-blaze`, and the harness's content-addressed copy
  `~/.cache/blaze/upstream-tests/binaries/291d6df9…/bazel`.
