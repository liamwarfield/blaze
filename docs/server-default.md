# The persistent server as Blaze's default mode

Preparation for root's decision (2026-12-03, brought up to date the same evening): what still
depends on the opt-in
(`BLAZE_SERVER_MODE=daemon`), the known behaviour differences between Blaze's server and Bazel's,
and the one-line flip with its guard. The flip itself waits for root and for the
incremental-builds review.

Evidence: suite run of checkpoint 51 (`blaze-ebfc600-daemon`, server mode) keeps 2,858 of 2,907
functions (46 fail, 3 skip). Every one of the 46 also fails with one process per command
(`blaze-ebfc600`: 154 fail). No function fails only in server mode. In
`//src/test/shell/integration:client_test` (52 functions), server mode failed 2 (`test_sigquit`,
since ported and passing: label `server-5-sigquit`; `test_local_startup_timeout`, see B1), one
process per command 17.

## 1. The flip

`crates/blaze_client/src/server.rs`:

```rust
pub const DEFAULT_SERVER_MODE: ServerMode = ServerMode::InProcess;   // flip: ServerMode::Daemon
```

`BLAZE_SERVER_MODE` unset means `DEFAULT_SERVER_MODE`; `inprocess`, `daemon` and `jvm` keep their
meaning. `--batch` already runs in this process in every mode (`blaze.rs`, `RunClientServerMode`),
so after the flip `--batch` selects one process per command, as in Bazel.

Guards:
- `server::tests::unset_mode_is_the_default_and_explicit_values_keep_their_meaning` (unit test).
- `crates/blaze_client/tests/client_test.rs` asks for its mode explicitly (`inprocess` for the
  probe-server tests, `jvm` for `test_local_startup_timeout`), so it passes with either default.
- `scripts/server/default-mode-check <binary>`: runs `cargo test -p blaze_client`, then the
  upstream `client_test` target with the binary in three settings (variable unset, `inprocess`,
  `daemon`) and prints every function whose result differs; it fails when the unset run differs
  from the run of the mode `DEFAULT_SERVER_MODE` names.

First run (2026-12-03, binary blaze-rel of tree 940b36ad plus uncommitted work, sha256 prefix
2ff68c3a812d, `client_test` whole, 47 functions): unset 30 pass / 17 fail, `inprocess` the same
(the guard holds: default = inprocess), `daemon` 46 pass / 1 fail (`test_local_startup_timeout`,
B1). The 16 functions that differ pass only in `daemon`: test_batch, test_nobatch,
test_client_debug_change_does_not_restart_server, test_multiple_commands_same_output_base,
test_multiple_requests_same_server, test_no_server_restart_if_options_order_changes,
test_noblock_for_lock_new_server, test_noblock_for_lock_reuse_server,
test_server_not_restarted_when_only_TMPDIR_changes, test_server_restart_due_to_startup_options,
test_server_restart_due_to_startup_options_with_client_debug_information,
test_server_restart_if_number_of_option_instances_{decreases,increases},
test_server_restarted_on_explicit_heap_dump_path_change, test_shutdown_different_options,
test_sigquit.

## 2. What depends on the opt-in

### 2a. Code and tests

| Place | Today | At the flip |
|---|---|---|
| `crates/blaze_client/src/server.rs` | `DEFAULT_SERVER_MODE`, the mode table | the one line; update the doc comment of `ServerMode` |
| `crates/blaze_client/src/blaze.rs`, `signal_handler.rs` | comments name `BLAZE_SERVER_MODE=daemon` as the opt-in | wording only |
| `crates/blaze/src/main.rs` | server detection by argv (`-jar`, `--add-opens`) | nothing |
| `crates/blaze_runtime/src/commands/clean.rs` | comment on the daemon's jvm.out | nothing |
| `crates/blaze_client/tests/client_test.rs` | three tests ignored "needs a long-lived server (W8)": `test_noblock_for_lock_reuse_server`, `test_noblock_for_lock_new_server`, `test_multiple_commands_same_output_base` | portable now (the upstream versions pass in server mode); port them on the daemon (stand-in `daemonize` exists in the file) |
| in-process runtimes in tests (`BuildIntegrationTestCase`, `BuildViewTestCase`, ...) | no client | nothing |

### 2b. Scripts that set the mode explicitly (unchanged by the flip)

33 scripts export `BLAZE_SERVER_MODE=daemon` (one, `server/interop-client`, also `jvm`):
`server/seq`, `server/soak`, `server/ut-wrapper`, `server/interop-client`, `oracle/record`
(option, recorded in `oracle_common.py`; `surfaces.py` masks the variable in `--client_env`),
`incremental/{fuzz,stress,watchfs,seq-probe,remote-seq,reuse-check,arena-growth,graph-metrics,retained-objects,repo-contents-cache-gc}`,
`remote/{pool-probe,gaps-probe,gauth-probe,lease-probe,ac-compare,targets-probe}`,
`remote-http/{downloader-probe,commands-probe,decompression-probe,http-cache-probe,http-variants-probe,early-answer-probe}`,
`rrc-probe/{rrc-probe,repo-remote-exec}`, `sky-edges/compare`. At the flip the variable becomes
redundant; nothing breaks.

### 2c. Scripts that rely on today's default (one process per command)

53 scripts run a Blaze binary without setting the mode. After the flip each would start a
persistent server per output base and leave it running (AGENTS.md: every probe server gets
`--max_idle_secs=60` and a `shutdown`, at most two alive). Each needs one of: `--batch` (one
process per command, as Bazel), `BLAZE_SERVER_MODE=inprocess`, or a `--max_idle_secs=60` plus a
`shutdown` at the end:

`actions-probe/run`, `bep-matrix`, `bytes/{compare,run,telemetry-compare}`, `cmds/compare`,
`config/compare`, `exec2/compare`, `java/compare`, `macros/compare`, `mod/compare`,
`query/compare`, `remote/{bep-interrupt-probe,caps-matrix,compare-grpc-log,evict-probe,matrix,modes,oracle-run,platform-probe,replay,second-build}`,
`remote-http/authput-dist`, `repo-gaps/{compare,stress-rcc}`, `run/compare`,
`server/{common.py,interop-server}`, `starlark-debug/e2e`, `starlark/interp-diff`,
`tests/compare`, `textproto/compare`, `upstream-tests/run` (see below), `w1/compare-info`,
`w2/run-mod`, `w3/{build-loop,deleted-packages-probe,oracle-repos,query-compare}`,
`w4/{compare-config,interrupt-probe,oracle-probe,probe}`, `w4a/run`, `w5r/compare-repos`,
`w6/replay-spawns`, `w6b/replay-build`, `w7/replay-tests`,
`workerd/{bench,compare-repos,run,triage}`.

`scripts/upstream-tests/run` runs the binary it is given: the one-process-per-command pass
(today the plain binary) needs a wrapper that sets `BLAZE_SERVER_MODE=inprocess` after the flip
(`server/ut-wrapper` makes only `daemon` wrappers; `server/default-mode-check` makes all three).
The protected referee and gate (`scripts/oracle`, `scripts/gate`) record the mode they run in;
whether recorded baselines move to server mode is root's decision.

### 2d. Docs

`docs/porting-status.md` (two places: "opt-in, `BLAZE_SERVER_MODE=daemon`"), `docs/upstream-tests.md`
(server-mode runs through `ut-wrapper`), `docs/decisions.md` (the opt-in ruling; a new entry for
the flip), `AGENTS.md` (probe-server rules already cover servers; add: probes that want one
process per command pass `--batch`).

## 3. Behaviour differences between Blaze's server and Bazel's

Not yet ported or declared. Declared deviations already recorded (JVM thread numbers, GC
records, `ModuleActionContextRegistry` order, JVM `info` items per D15, `--host_jvm_args=-Xbogus`,
SIGQUIT dump frames) are not repeated.

| # | Difference | Java reference | What it takes |
|---|---|---|---|
| B1 | `--host_jvm_args=-agentlib:jdwp=...,suspend=y` and `--host_jvm_debug`: the JVM waits for a debugger before the server starts, so the client gives up after `--local_startup_timeout_secs` ("couldn't connect to server"); Blaze's server ignores JVM flags and comes up. `client_test#test_local_startup_timeout` fails in server mode for this alone (the client's timeout itself is ported and tested). | src/main/cpp/blaze.cc:459 GetServerExeArgs (jdwp agent); blaze.cc:857 ConnectOrDie | Root's decision: declare (Blaze has no JVM debugger), or emulate the agent's suspend (the server blocks before serving until a connection on the agent's address). |
| B2 | Other `--host_jvm_args` (`-Xmx`, `-XX:*`, `-D*` other than `java.util.logging`, trust and key stores, `BAZEL_TRACK_SOURCE_DIRECTORIES`) are accepted and ignored; the stores and `BAZEL_TRACK_SOURCE_DIRECTORIES` are rejected with BAD_ARGV. No decision entry lists them as one table. | blaze.cc:390 GetServerExeArgs | A decisions.md entry with the table of server-mode report 2026-12-03 (accepted silently / used / rejected, and why). |
| B3 | Memory pressure: `MemoryPressureModule` / `HighWaterMarkLimiter` (clears the syscall cache on a tenured-space GC notification), `--gc_thrashing_limits`, `--experimental_oom_more_eagerly_threshold`, `RetainedHeapLimiter` have no trigger without a JVM heap; a long-lived server keeps its caches until a command or idle task clears them. `shutdown --iff_heap_size_greater_than` reads the process's resident memory (D15). | lib/runtime/MemoryPressureModule.java:31; lib/runtime/MemoryPressureListener.java; lib/runtime/GcThrashingDetector.java | Declare, or a resident-memory trigger with Java's thresholds (needs a ruling: the figures are JVM heap fractions). |
| B4 | `query` fetches an external repository during the loading phase where Java fetches it before `LoadingPhaseStartedEvent`; with a slow repository rule the oracle prints " no actions running" progress lines (the UI with no status and no package progress) and Blaze prints "Loading: ... currently loading: @@+r+slow//". | lib/runtime/UiStateTracker.java:1289 writeExecutionProgress; the query command's target pattern evaluation | The query thread: order of the repository fetch in query's target-pattern phase. |
| B5 | `IncludeScanningModule$IncludeScannerLifecycleManager.executorCreated` record and the `SwigIncludeScanningContext` registration (26 against 28 `ModuleActionContextRegistry` records per session). | lib/includescanning/IncludeScanningModule.java | The execution thread (assigned). |
| B6 | Thread names: the kernel cuts Blaze's thread names to 15 bytes (`Signal Dispatch`), and the main thread is named after the binary (`blaze-bin`) where Java's is `main`; visible in the SIGQUIT dump and `/proc`. | (JVM) | Declare, or name the main thread `main` at server start (`prctl(PR_SET_NAME)`). |
| B7 | The three client_test functions ignored in the Rust tests (2a) are covered only by the upstream suite. | client_test.sh:465, :498, :286 | Port them on the daemon in `client_test.rs`. |
| B8 | A server that halts on a crash: the client prints "Server terminated abruptly (error code: 14, error message: '<transport text>', ...)" with exit 37 on both sides; the transport text is grpc-c++'s for how the socket ended. The JVM halts with unread client bytes in its socket (an RST: 'recvmsg:Connection reset by peer'); Blaze's server has read everything (a FIN: 'Socket closed'). A SIGKILL during a command gives 'Socket closed' on both sides. | blaze.cc:2156; grpc-c++ transport | Declare (the text names the TCP close, not Bazel's behaviour). The client maps both closes to grpc-c++'s texts (`command_server.rs`). |
| B9 | After an interrupted command, Java's thread interrupt status has been consumed by the `InterruptedException` (the finalizations evaluate normally); Blaze's evaluator keeps its flag until `clear_interrupt`, which nothing in the command lifecycle calls. `getConfiguration` (the convenience symlinks) is ported with `callUninterruptibly`; the other finalizations are not yet checked. | Uninterruptibles.java:30; ExecutionTool's `finally`; BuildTool.stopRequest | In progress (server-5): port where Java consumes the status, with an oracle case (a build interrupted in an action, then the symlinks and the next command). |

Checked equal on 2026-12-03, evening (binary blaze-rel of tree 2afb6ae9 plus uncommitted work):
- A server crash in three cases, the server-side half of the client item (`probe-crash.sh`,
  `probe-crash1.sh`):
  - a crash in a command (a second command after a `--starlark_cpu_profile` file error, "Profiler
    already active", thrown before the dispatcher's `try`): the server halts, and the client
    prints "Server terminated abruptly", exit 37 (transport text: B8);
  - SIGKILL during a command: the same, 'Socket closed', exit 37;
  - SIGKILL while idle, then a command: a new server starts silently, exit 0.

  The port: the dispatcher catches a crash only inside `execExclusively`'s `try`
  (BlazeCommandDispatcher.java:486). An earlier one halts through the command thread's
  uncaught-exception handler, and the gRPC observer of a dying command thread no longer ends its
  stream with OK.
- A crash inside the `try` before the UI is set up (the remote thread's `gauth-probe` gdch case):
  only the server-start line and exit 37 on both sides. The port: `RemoteModule.beforeCommand`
  now runs in the dispatcher's module loop, as in Java, so its "Invocation ID" event and the
  crash report do not reach the client. The crash's failure detail names the Java exception class
  ("java.lang.NullPointerException", "java.lang.IllegalStateException").
- Where execution is set up (L-1 of review 2026-12-03-server-lifetimes-steps, `probe-l1.sh`):
  the java.log records of the registries, the action cache and the output check, command by
  command, `--nobuild` and a loading failure included.

Checked equal earlier on 2026-12-03 (five-command session and probes, binary blaze-rel of tree
940b36ad plus uncommitted work): action cache loaded once per server and cleared by `clean`;
the sandbox tree deleter per server (`setThreads` after every command, one `shutdown` at server
shutdown; "Finishing 3 pending" on both sides from the same start state); `info` scans before
the baseline configuration is injected (662 = 662); the `SpawnCache` registration
(`RemoteSpawnCache` placeholder); the crash text of a function default; SIGQUIT (dump in jvm.out,
server goes on; `client_test#test_sigquit` passes); `--max_idle_secs`; `clean --expunge` shuts
the server down (upstream `client_test` passes in server mode); computation steps counted in
every command of a server.

## 4. Blockers for the flip

1. B1: root's decision on the debugger agent (declare or emulate); `client_test#test_local_startup_timeout`.
2. 2c: the 53 scripts that rely on one process per command (and `scripts/upstream-tests/run`'s
   one-process pass) must choose `--batch` or `inprocess` first, or the machine collects servers.
3. The incremental-builds review (three blocking findings) — root's condition.
4. Root's decision on the referee and gate baselines (server-mode recordings).

5. B9: the interrupt status after an interrupted command (server-5, in progress). With one process
   per command no later command shares the evaluator, so only server mode can see it.

Not blockers (declare or follow up): B2, B3, B6, B7, B8; B4 and B5 belong to other threads.
