# Review: runtime, server, remote and repository area at checkpoint 61 (re-check of review 59)

- Reviewer: read-only reviewer of the runtime, server, remote and repository area (Fable 5.2),
  the same role that wrote `docs/reviews/2026-12-23-runtime-remote-59.md` (STOP at `a99b8abe`,
  blocking F1, F2, F3, F4).
- Commit read: `fdc9c48f25732531645cd919c30601fc95179e2f` (checkpoint 61).
- Range: `a99b8abe0375a0a1d05b59cd8789b1fba47e604d..fdc9c48f` (41 commits).
- Clock readings (each from a `date` call): start `Thu Dec 24 01:40:58 AM MST 2026`; report
  written `Thu Dec 24 01:47:03 AM MST 2026`.
- Everything was read with `git show fdc9c48f:<path>`, `git diff a99b8abe fdc9c48f -- <paths>`
  and `git grep <pattern> fdc9c48f`; nothing from the working tree. No Cargo, Bazel, Blaze or
  oracle run; no network; no subagent; no git index command. Line numbers are at the commit; a
  `~` marks a line taken from a diff hunk and good to a few lines. No JDK or library source text
  is in this report; library and JDK places are cited by file and line only.

## Verdict in short

**PASS**, bound to `fdc9c48f`. F1, F2, F3 and F4 of review 59 are closed in the code, each read
against the Java or C++ at the pin and not against the decisions entry. No new blocking finding.
`unported!`, `unimplemented!` and `todo!` sites in `crates/**/*.rs`: 0 by grep at the commit.

Conditions that go with the PASS (none blocks; each is a listed finding with an owner's step
owed): G1 (the one behaviour difference found in the range), G2 and G3 (rows owed), and the open
check root already lists for R1 (no probe reads a path through the resolver).

My choices, since I may not ask:
- G1 (an uninterruptible wait where the library's is interruptible) is ranked S2 and not
  blocking: its window is the time between the credential executable's exit with code 0 and the
  end of its output, which is longer than a moment only when a descendant of the executable
  keeps the pipe open. It is not marked in the code; the fix or a PORT note with a row is owed.
- G2 (Bazel's readers of system properties that the owners' table leaves out) is ranked S3 and
  not blocking, unlike F3 of review 59: there valid input was refused without a row; here each
  site states in its own comment how the value is fixed, and what is missing is the list entry.

## Counts

| Rank | Count | Blocking | Findings |
|------|-------|----------|----------|
| S1   | 0     | 0        | none |
| S2   | 4     | 0        | G1 (new); F7, F8 (carried, text or expectation only); G4 (note, not shown wrong) |
| S3   | 5     | 0        | G2, G3 (new); F10, F11 (carried); R1's open check |
| S4   | 7     | 0        | G5 to G9 (new); F13, F17, F18 (carried, counted once as "carried S4") |

## What was read

- `AGENTS.md` (the Reviewers section), `PORTING.md` (markers and PORT notes, by grep),
  `docs/reviews/2026-12-23-runtime-remote-59.md` whole, `docs/decisions.md` entries from
  2026-12-23 19:16 to 2026-12-24 01:27 whole, `docs/not-ported.md` and
  `docs/missing-features.md` by grep and rows 65 to 77 with the system-property table.
- The whole diff of the range for: `blaze_client/src` (blaze.rs, platform.rs,
  startup_options.rs), `crates/blaze/src/main.rs`, `blaze_remote/src` (bazel_output_service.rs,
  combined_cache.rs, common/errors.rs, runtime.rs, util/utils.rs,
  util/virtual_thread_executor.rs, remote_retrier.rs, remote_execution_service_download.rs,
  disk/disk_cache_garbage_collector.rs, authandtls/google_credentials.rs),
  `blaze_remote/tests` (bazel_output_service_test.rs, combined_cache_test.rs),
  `blaze_runtime/src` (runtime.rs, commands/build.rs, build_remote.rs, bep.rs, clean.rs, info.rs,
  query.rs, cquery.rs, aquery.rs), `blaze_repo_rules/src/setup.rs`.
- Whole files at the commit: `blaze_util/src/system_properties.rs`,
  `blaze_packages/src/execution_requirements.rs`,
  `blaze_actions/src/actions/execution_requirements.rs`.
- Parts at the commit: `blaze_buildtool/src/buildtool/execution_tool.rs` (:1000-1030,
  :1285-1365, :1560-1640), `blaze_sky_exec/src/skyframe_action_executor.rs` (:1814-1950),
  `blaze_sky_exec/src/lib.rs` (:75-115), `blaze_sky_top/src/execution_phase.rs` (:80-110),
  `blaze_actions/src/actions/action.rs` (:85-145),
  `blaze_sky_exec/src/recursive_filesystem_traversal_function.rs` (:40-80),
  `blaze_shell/src/util/os.rs` (:60-110), `util/cpu.rs` (:60-100),
  `blaze_remote/src/remote_module.rs` (:796-822), `blaze_runtime/src/commands/cquery.rs`
  (:245-262, :330-400), `blaze_runtime/src/runtime.rs` (:1722-1740).
- Java and C++ at the pin: `remote/BazelOutputService.java` (:200-392, :728-742),
  `buildtool/ExecutionTool.java` (:480-500, :530-545, :575-590), `buildtool/BuildTool.java`
  (:930-962), `runtime/commands/CleanCommand.java` (:135-160), `remote/util/Utils.java`
  (:104-125, :515-535, :552-620), `remote/Retrier.java` (:245-335),
  `remote/RemoteExecutionService.java` (:896-910, :1368-1392),
  `remote/RemoteExecutionCache.java` (:180-192), `remote/RemoteOutputService.java` (:73-90,
  :205-232), `vfs/OutputService.java` (:236-258), `remote/RemoteModule.java` (:1284-1304 and the
  assignments of `outputService` and `actionInputFetcher` by grep),
  `skyframe/SkyframeExecutor.java` (:650-672), `skyframe/CompletionFunction.java` (:232-244),
  `bazel/BazelRepositoryModule.java` (:318-337), `actions/ActionKeyComputer.java` (:28-48),
  `skyframe/TrackSourceDirectoriesFlag.java` (:22-45), `actions/ExecutionRequirements.java` (all
  string constants, by script), `util/DetailedExitCode.java` (constructors by grep),
  `runtime/BlazeCommandDispatcher.java` (:486-500); `src/main/cpp/blaze.cc` (:1325-1405 and the
  callers of `PrepareEnvironmentForJvm`, `WithEnvVars` and `GetProcessedEnv` by grep),
  `blaze_util_posix.cc` (:275-302, :455-475). Every `System.getProperty(`,
  `Boolean.getBoolean(`, `Integer.getInteger(`, `Long.getLong(`, `System.getProperties()` and
  `StandardSystemProperty.` under `src/main/java` (bare-name grep; Android, Windows, buildjar,
  docgen and the remote worker left out). Every `catch (Exception`, `catch (RuntimeException`,
  `catch (Throwable` under `lib/remote`.
- Library source on disk, for control flow only: `work/remote-9/src-gauth-1.23/com/google/auth/
  oauth2/PluggableAuthHandler.java` (:180-266).
- Records and reports (sha256 checked with `sha256sum`; used for counts, names, order, exit
  codes and printed result strings only): `work/remote-9/answers-2026-12-24-e.md` (f30421b8…,
  read whole), `work/remote-9/pluggable-auth-probe/record.txt` (c1535ec8…, 1 line),
  `pluggable-auth-probe-afterint/record.txt` (f1e14977…, 1 line),
  `pluggable-auth-probe-timeout/record.txt` (0f7ebe7a…, 1 line),
  `jdk-process-wait/record.txt` (4062b5b0…, sum only), `work/server-5/probe-track/
  oracle-record.txt` (1b0bef69…, sum only).
- Probe tools new or changed in the range, by their rule-bearing lines: `scripts/server/
  sysprop-probe`, `env-prep-probe`, `track-dirs-probe`, `jdk-props-record`, `scripts/remote/
  pluggable-auth-probe`, and the diffs of `scripts/remote/oracle-run` and `gauth-probe`.

## What was not read

- `blaze_bes`, `blaze_network`, `blaze_repo_fetch`, `blaze_bzlmod`, `blaze_bzlmod_model`,
  `blaze_server`: no change in the range by `git diff --stat`; not read.
- `scripts/proxy`: no change in the range; not read.
- The tests diff of `blaze_client` (client_test.rs, startup_options_test.rs), of
  `blaze_runtime/tests`, `blaze_remote/tests/remote_execution_service_test.rs`, and the bodies
  of `crates/blaze/tests/run_environment_test.rs` and `track_source_directories_test.rs` beyond
  their headers, test names and `#[ignore]` lines.
- `blaze_actions` beyond `execution_requirements.rs` and `action.rs:85-145`
  (artifact_path_resolver.rs, template files and the aquery dump are another area's).
- The server-5 records `66591d1b`, `a361185b`, `3eeddaf3`, `9d95e8f2`, `ecb67479` (not opened;
  two hold a home path), the try-swap logs, the guard's run directories and binaries.
- The probe tools' bodies beyond the lines that carry the machine rules.
- The three staged steps outside the tree (exec-6's B-4 and important-output-handler steps,
  server-5's S5-C) are not findings and were not read.
- No test was run; every statement about a test is from its text.

## Item 1: F1 to F4 of review 59

### F1 (S1): closed

`crates/blaze_remote/src/bazel_output_service.rs` at the commit: `start_build` (:364-446)
returns `AbruptExitOrInterrupted::Interrupted` when the call's error is an interruption (:417-418)
and the `StartBuild failed` exit otherwise (:420); `finalize_build` (:521-558) clears the build's
state first and then does the same (:546-547); `clean` (:691-720) returns
`ExecException::Interrupted` (:700-701). Java: `BazelOutputService.java:203-205` and `:241-252`
(catch of `IOException` only), `:369-388` (the `finally` clears the state whatever leaves),
`:733-739`.

Carried through to the build's end: `execution_tool.rs:1572` and `:1612` return the carrier;
`blaze_runtime/src/commands/build.rs:4483-4494` turns `Interrupted` into
`BuildToolError::Interrupted` at the four call sites (:2626, :3175, :3401, :3510), which is the
arm of `BuildTool.java:943-960`; `clean.rs:230-231` returns `CleanError::Interrupted`, as
`CleanCommand.java:148-152`. The retrier under the call lets an interruption pass
(`retrier.rs:394`; `Retrier.java:271-272`).

Tests: `bazel_output_service_test.rs` `blaze_only_interrupted_clean_is_interrupted`,
`…_start_build_…`, `…_finalize_build_…` (the last also starts a new build afterwards, which is
the `finally`). Their expectation is the Java path.

One `unreachable!` came with it: `execution_tool.rs:1351`, the `Interrupted` arm of
`prepare_for_execution_with_action_cache`. Its note names its callers; by grep they are
`cquery.rs:387` (config with `remote: Default::default()`, :346) and `prepare_for_execution`
(:1303), whose one caller is `bin/blaze-build-replay.rs:885`. Java's cquery does not run
`prepareForExecution` at all. Accepted as root ruled (decisions 19:16 (b)); see G9.

### F2 (S2): closed

The rejection is now the unchecked carrier (`virtual_thread_executor.rs:64-70`), and
`runtime.rs:42-56 get_from_future` crashes with its `toString()` where `Utils.java:117` rethrows
it; `util/utils.rs wait_for_bulk_transfer` crashes the same way (:752-760) and
`merge_bulk_transfer` wraps it as an `IOException` with the cause (:860-866), as
`Utils.java:611-613`. The one caller that catches `Exception` around the wait
(`RemoteExecutionService.java:1374-1382`) runs its block first and crashes after it
(`remote_execution_service_download.rs:1431-1451`).

Checked against the other catch-all sites of `lib/remote`: `Retrier.java:273` catches the
unchecked exception, records the failure on the circuit breaker and rethrows it unless the
classifier calls it transient; the port's crash at `get_from_future` passes the retrier without
that record. The process ends in a crash either way, so no difference is observable; noted, not
a finding. `Utils.java:523` (`refreshIfUnauthenticated`) rethrows likewise.

The test `blaze_only_chunked_download_after_release_is_refused` now asserts the crash at both
waits; its expectation is the Java path. A PORT note says a Java `Error` has no carrier
(download.rs ~:1436); honest.

### F3 (S2): closed

- `-DBAZEL_TRACK_SOURCE_DIRECTORIES` is ported: the server's JVM flags fill the one property map
  (`blaze_runtime/src/runtime.rs:58-68`, `blaze_util/src/system_properties.rs`), called from
  `crates/blaze/src/main.rs:83-87` (in-process) and `:133` (server process); the reader is
  `recursive_filesystem_traversal_function.rs:48-70` against
  `TrackSourceDirectoriesFlag.java:28-33`. The refusal is gone from
  `startup_options.rs:1176-1191`.
- The trust store and key store arguments are still refused (`startup_options.rs:1176-1191`,
  `blaze.rs:3300-3308`, exit BAD_ARGV), now as a recorded skip: `docs/not-ported.md:101`. The
  row states the reason (no JVM, no JSSE) and that the gap is on the user's list. The message
  text changed with it and the client test follows (decisions 22:56 (4)).

### F4 (S1): closed

- Daemon mode with the server in this process: `blaze.rs:2115-2125` replaces `environ` with the
  block `CharPP(env)` builds (`platform.rs:1822-1830`; `blaze_util_posix.cc:279-300`, handed to
  `posix_spawn` at :469; `blaze.cc:983-985`). The map is `blaze.cc:1328-1402` (ported at
  `blaze.rs:2690`).
- Batch mode in this process: `blaze.rs:1745` keeps `WithEnvVars` applied for the life of the
  process, as the C++ execs inside that scope (`blaze.cc:804-805`).
- The `run` exec request: the block is built aside from the client's saved entries
  (`platform.rs:1852-1860`, `:1880-1905`) and given to `execve` (`platform.rs:500-532`), in
  place of the C++'s `unsetenv`/`setenv` then `execv` (`blaze.cc:2175-2184`). `--client_env` is
  taken before any of this (`blaze.rs:3260`, `option_processor.cc:562`), as the C++ comment at
  `blaze.cc:1326-1327` requires.
- Tests: `crates/blaze/tests/run_environment_test.rs` (two cases, `#[ignore]`, expectations from
  the oracle's P-env record 3eeddaf3…, names and order only) and the two unit tests in
  `platform.rs`. The PORT notes say which C library rules are not recorded.

Not a finding, a limit: after `replace_environ_with_server_environment` the client's own later
reads of the process environment (if any) see the server's block, which differs from its own by
`LC_ALL` and the removed names. I found no such read after `StartServerAndConnect` that the C++
makes, but I did not list every `get_env` call of the client.

## Item 2: non-blocking findings of review 59

| Finding | State at fdc9c48f |
|---|---|
| F5 default repository cache | **Fixed.** `query.rs:368-373`, `info.rs:172` pass the output user root; `setup.rs:669-699` against `BazelRepositoryModule.java:322-330`; new `default_repository_cache_test.rs`. The Blaze-only refusal for a caller without a root is marked (`setup.rs:671-675`). |
| F6 interruption printed as IOException | **Fixed.** `common/errors.rs:358-364`; `interrupted()` has a null message (:251-252, :309-314). |
| F7 `"Credentials failed to obtain metadata"` | **As listed.** `grpc/channel.rs:780`; no record. |
| F8 values from library source | **As listed** for the two `HttpResponseException` prefixes (`google_credentials.rs:1533`, `:3641`) and the retryable list (:47). T4's note is corrected (F16). |
| F9 exclusive-test warning row | **Fixed.** `docs/not-ported.md:102`. |
| F10 NUL in a command | **Changed.** The credentials site is gone (it starts through `JavaProcessBuilder`, `google_credentials.rs` ~:1930-1940); `blaze_runtime/src/runtime.rs:1732-1736` is as listed. |
| F11 transport causes in the gRPC log | **As listed.** `logging/logging_interceptor.rs:238`. |
| F12 rows owed | **Fixed.** Row 101 for the stores; the environment and the track flag are ported. |
| F13 test wider than the record | **As listed** (file unchanged in the range). |
| F14 "Error in %s" log line | **As listed, now a row:** `docs/missing-features.md:80` (row 27, LOG). |
| F15 stale PORT note at the NUL sites | **Half.** One site left, `runtime.rs:1732-1735`, with the same stale sentence. |
| F16 stale test comment | **Fixed.** `google_credentials.rs` ~:4978-4983. |
| F17 `COMMAND_DOWNLOADS` slot | **As listed.** |
| F18 poll-driven task model note | **As listed.** |

## Item 3: what changed in the range

### (a) System-property readers

`blaze_util/src/system_properties.rs` (another area's) is fed once per process by
`blaze_runtime::runtime::configure_from_jvm_flags` (`runtime.rs:58-68`), which asserts that no
read came first. Landed readers at the commit: `BAZEL_TRACK_SOURCE_DIRECTORIES` (above),
`ACTION_KEY_UNIQUIFIER` (`blaze_actions/src/actions/action.rs:110-117` against
`ActionKeyComputer.java:33-34`; a bad value is a crash with the recorded text, the unrecorded
forms are named in its note), and in `blaze_shell` `blaze.os`, `os.name` (`util/os.rs:87-93`;
`OS.java:68-70`), `os.arch` (`util/cpu.rs:77`; `CPU.java:56`), `java.io.tmpdir`
(`util/command_builder.rs:92`; `CommandBuilder.java:117`).

Client side: `blaze_client` does not depend on `blaze_shell`, `blaze_actions` or the map
(Cargo.toml and grep), so no client path reads a property before the server's flags are applied.

Readers in this area that are not yet on the map are rows 68 to 71 and 73 to 77 of
`docs/missing-features.md` (lines 121-130), each with its Java line; S5-C holds five of them
and is outside the tree by the user's pending decision. Findings: G2, G5, G6.

### (b) `execution_requirements.rs` in blaze_packages, re-exported by blaze_actions

By script: 31 string constants in `ExecutionRequirements.java` of the form the port carries, 31
in `blaze_packages/src/execution_requirements.rs`; every name, cited line and value agrees. The
file in `blaze_actions` is seven lines, a glob re-export. No other copy of the checked literal
values is left under any `crates/*/src` (grep of eleven of them). The "skipped, no caller at the
pin" note for `WORKER_MODE_ENABLED` and `WORKER_MULTIPLEX_MODE_ENABLED` holds: the two names
occur only in their defining file under `src/` (bare-name grep of `.java` and `.bzl`). No
finding.

### (c) Pluggable auth in `authandtls/google_credentials.rs`

`executable_response` (~:1918-2045) against `PluggableAuthHandler.java:182-261` (the file on
disk): split on single spaces, the process environment plus the variables, stderr into stdout,
`start()` outside the `try` so its `IOException` goes up as it is (:196), the output read on
another thread, `waitFor(timeout)` (:219), TIMEOUT_EXCEEDED, EXIT_CODE, INVALID_RESPONSE and
INTERRUPTED each after `destroy`, a runtime exception of the parse passing both catches without
`destroy`, and `destroy` after success (:260). The port agrees with each of these.

Texts with a record of a run: INTERRUPTED with the `InterruptedException` class alone (record
c1535ec8…, 1 line; the `afterint` record f1e14977… shows the same text), TIMEOUT_EXCEEDED (record
0f7ebe7a…, 1 line). The two start-failure texts cite record 012e996e… (seen in review 59).
Without a record: EXIT_CODE's and INVALID_RESPONSE's texts and the `ExecutionException` form of
INTERRUPTED (the code cites the `execexc` lines of 4062b5b0…, which I did not open). Text only.

Findings: G1, G7.

### (d) The path resolver from the remote side

`SkyframeActionExecutor::supports_path_resolver_for_artifact_values` (`blaze_sky_exec/src/
skyframe_action_executor.rs:1902-1904`) answers by the presence of the `RemoteOutputTree`
context; `create_path_resolver_for_artifact_values` (:1917-1938) builds a
`RemoteActionFileSystem` over the important inputs and the resolver onto it;
`PathResolverFactoryImpl` (`lib.rs:89-112`) asks the first and falls back to `IDENTITY`. Java:
`RemoteOutputService.java:215-217` and `:220-230`, `OutputService.java:244-254`,
`SkyframeExecutor.java:657-669`, `CompletionFunction.java:238-240`.

The condition agrees: Java's answer is "the output service is `RemoteOutputService` and it has
a fetcher" (`RemoteOutputService.java:86-90`; the fetcher is set at `RemoteModule.java:1296-1300`
whenever that service is the output service), and `BazelOutputService` keeps the default false.
The port creates the tree context for a build with any cache and without
`--experimental_remote_output_service` (`remote_module.rs:813-819`). `pathEntries` is dropped
with a note; the only implementation does not read it (`RemoteOutputService.java:220-230`).

The guard report (f30421b8…): three cold runs, each exit 0, 53 actions, 71 BEP lines; 115 of 116
URIs equal in each of the three pairs, the differing key `command.profile.gz` in all three. It
shows no regression. As the report says itself, it does not show that the resolver is used: the
uploader decides "remote" from metadata. **Open check (S3, not blocking):** a probe in which a
path is read through the resolver (a top-level tree artifact that exists only remotely). It
stays on root's list as recorded in decisions 01:27 (1).

## Item 4: unported paths under another name

Scan of every added line of the area's `src` diff for `unreachable!`, `panic!`, `.expect(`,
"left out", "skipped", "no caller", "never", "PORT:". Result:

- `panic!` sites added: the three crash forms of F2 (Java crashes there), the
  `IllegalStateException` of `to_query_engine_detailed_exit_code` (`build.rs` ~:1470; no Java
  constructor makes a failing code without a `FailureDetail`, `DetailedExitCode.java:78-87`), the
  reader-thread panic rethrow in `executable_response`. None stands for a path Java supports.
- `unreachable!`: one, G9 (accepted invariant of a Blaze-only helper).
- Default "none" answers: `CommandInterruptionEnvironment` (`build.rs` ~:1487-1527) answers all
  four questions of `BuildTool.java:943-960` from the real environment for build, cquery and
  aquery. None found.
- Event-bus subscriptions: `RemoteExecutionService.onBuildInterrupted` is now a subscriber of
  the command's bus (`build_remote.rs:751-775`, `:1244-1255`; registered at `build.rs:748`). Its
  `onBuildComplete` is still a direct call, said so in a PORT note. The registration point
  differs from Java's (`RemoteActionContextProvider.java:189`, at creation); that is a row
  (decisions 20:15 (2), 01:27 (6)).
- Profiler tasks: `markPhase(PREPARE)` and `markPhase(EXECUTE)` added at Java's places
  (`build.rs` ~:2573-2576, ~:2877-2880; `ExecutionTool.java:617`, `:458`).
- "Left out" notes measured by Bazel's callers: the note in `system_properties.rs` that Bazel
  sets no property but one holds by grep (`ProxyHelper.java:384` only). G2 is where a list, not
  a note, leaves readers out.

No unported path under another name found in the range.

## Item 5: new duplicates

- G6 (the `-D` flag parse exists twice).
- `ArtifactPathResolver`: the new port in `blaze_actions` (another area's) stands beside the
  older private enum in `blaze_remote/src/merkletree/merkle_tree_computer.rs:322-349`. Listed by
  its owners as DEDUP (`docs/missing-features.md:664`, `:760`). Not a new finding.
- `ThreadLocalRandom`: the copy in `remote_retrier.rs` is gone; one port in `blaze_util`
  (`remote_retrier.rs:165-171`). Fixed in the range.

## Findings

### S2

**G1 (S2, new, not blocking).** `crates/blaze_remote/src/authandtls/google_credentials.rs`
~:2008-2011: after the executable has exited with code 0, the port joins the reader thread with
`JoinHandle::join`, which an interrupt of the waiting thread does not end. The library waits
with an interruptible `get` (`PluggableAuthHandler.java:231`) and turns an interrupt into
INTERRUPTED after `destroy` (:252-258). Effect: a credential executable that exits 0 while a
descendant keeps its output open holds the command past an interrupt until the pipe closes.
Masked today (no probe case has such a descendant). No PORT note marks it. Owed: an
interruptible wait there with a test like the existing interrupt test, or a PORT note and a
DEVIATION row.

**G4 (S2 note, not shown wrong).** `crates/blaze_runtime/src/runtime.rs:58-68`: the server
panics if any code read a system property before the flags were applied. Java has no such
failure; it is a guard of the port's own order. Checkpoint 60's guard ran before the
`blaze_shell` readers landed (sh1, 01:24), so no end-to-end run at this commit shows that
nothing reads `OS::get_current()` or `CPU::get_current()` before the server starts in the
in-process mode. By reading, the client cannot (no dependency). The next guard settles it.

**F7, F8 (carried).** As in review 59.

### S3

**G2 (S3, new).** The system-property table of `docs/missing-features.md` (lines 132-155) says
it is the grep of Bazel's readers, but leaves out these, none of which reads the map and none
of which has a row: `runtime/commands/info/JavaHomeInfoItem.java:33`,
`JavaRuntimeInfoItem.java:34-36`, `JavaVirtualMachineInfoItem.java:34-37`,
`CharacterEncodingInfoItem.java:38-40` (`sun.jnu.encoding`), `util/OS.java:62` (`os.version`),
`util/SimpleLogHandler.java:670` (`user.name`), `vfs/FileSystemUtils.java:258` (`user.dir`),
`util/StringEncoding.java:149` and `runtime/BlazeCommandDispatcher.java:1083`
(`sun.jnu.encoding`), `bazel/repository/starlark/StarlarkOS.java:69`, `:81` and
`bazel/repository/DigestWriter.java:194` (under rows 76 and 77 by file name only). Each Blaze
site says in a comment how its value is fixed (for example `blaze_runtime/src/commands/info/
items.rs:694-860`, `blaze_shell/src/util/os.rs:68`); what is owed is a row each, or one row that
names them as JVM-own values with the reason.

**G3 (S3, new).** `google_credentials.rs:257` and `:321` read `user.home` for the well-known
credentials file, as the library reads the JVM's property; the reader is not on the map and not
in row 75, which names `OptionsUtils.java:171` only. A row or a reader with S5-C's `user.home`
step.

**F10, F11 (carried)**, and the open check of item 3 (d).

### S4

**G5.** `docs/missing-features.md:120` and `:125` (rows 67 and 72) and the table lines for
`ACTION_KEY_UNIQUIFIER` and `blaze.os` still say "fixed" although u67 and sh1 landed before the
commit. Rows 76 and 77 are half landed: `blaze_shell` honours `-Dos.name` and `-Dos.arch` while
`blaze_repo_rules` does not yet, where Java's readers all see one value. The rest is S5-C's.

**G6.** Two parsers of the server's `-D` flags: the new map
(`system_properties.rs:49-62`) and the older reader of `-Dfile.encoding=` in
`blaze_runtime/src/commands/info/items.rs:905-920`. The second should read the map.

**G7.** The markers in `google_credentials.rs` cite google-auth-library 1.24.1 (the version the
pin ships, `MODULE.bazel:158`), while the source tree remote-9 reads from is named
`src-gauth-1.23`. The cited lines (:182, :196, :219, :238, :260) agree with that file; whether
the file is 1.24.1 under an old directory name or 1.23 is owed in one line of remote-9's notes.

**G8.** `scripts/remote/pluggable-auth-probe` runs under `MemoryMax=1G`, not the 12G of the
rule's example; lower, so within the rule. Noted only.

**G9.** `execution_tool.rs:1347-1354`: the `unreachable!` arm names "both callers" in prose; the
second is reached through `prepare_for_execution` (:1303). The note should name that function
and `bin/blaze-build-replay.rs:885`, as the ruling of 22:08 (3) asks ("names every site that
could pass it").

**Carried S4:** F13, F17, F18 as in review 59; F15's one remaining site.

## Re-check asked for

None blocks. At the next review of this area: G1 fixed or rowed; G2 and G3 as rows; the
resolver probe of item 3 (d) if root orders it; the guard on a binary that holds sh1 (G4).
