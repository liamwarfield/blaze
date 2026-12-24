# Review: runtime, server, remote and repository area at checkpoint 59

- Reviewer: read-only reviewer of the runtime, server, remote and repository area (Fable 5.2).
- Commit read: `a99b8abe0375a0a1d05b59cd8789b1fba47e604d` (checkpoint 59 = `671045fe` plus `a99b8abe`).
- Range: `678f764df2e380e86332ab05b8c400bf3a7f0cd9..a99b8abe`.
- Clock readings (each from a `date` call): start `Wed Dec 23 06:57:44 PM MST 2026`; report written
  `Wed Dec 23 07:05:05 PM MST 2026`.
- Everything was read with `git show a99b8abe:<path>`, `git diff 678f764d a99b8abe` and
  `git grep <pattern> a99b8abe`; nothing from the working tree. No Cargo, oracle, Bazel or Blaze
  run; no network; no subagent. Line numbers are at the commit; a `~` marks a line taken from a
  diff hunk and good to a few lines.

## Verdict in short

**STOP**, bound to `a99b8abe`. Blocking findings: F1, F2, F3, F4 (below). The se-c landing
(item 1) holds: no deviation found in the order of checks, the exits or the placement of the
early-return `afterCommand`. The thread-per-task executor agrees with the JDK record, except for
what happens to a rejection after release (F2). Text-only differences are listed and do not block
(user's decision of 2026-12-22).

My choice, since I may not ask: I count the three known interruption sites of
`bazel_output_service.rs` (F1) as blocking although they predate the range and a fix is said to be
staged, because the task asks for the state of the commit and the sites are wrong behaviour on a
valid input (an interrupt) at that commit. I count the missing `docs/not-ported.md` rows (F3, F4)
as blocking because a refused or skipped path without a row is an unported path under another
name, which the task says blocks.

## Counts

| Rank | Count | Blocking | Findings |
|------|-------|----------|----------|
| S1   | 3     | 2        | F1, F4 (blocking); F5 (known, owed, recorded in decisions) |
| S2   | 5     | 2        | F2, F3 (blocking); F6, F7, F8 (text or expectation only, listed) |
| S3   | 4     | 0        | F9, F10, F11, F12 |
| S4   | 6     | 0        | F13 to F18 |

## What was read

- `AGENTS.md`, `PORTING.md`, `docs/decisions.md` entries from 2026-12-23 11:49 to the end (18:14),
  `docs/not-ported.md` (grep only), all at the commit.
- The whole diff of the range for the `src/` trees of `blaze_runtime`, `blaze_remote`,
  `blaze_repo_rules`, `blaze_repo_fetch`, `blaze_bzlmod`, `blaze_packages`; the tests diff of
  `blaze_runtime`, `blaze_remote`, `blaze_repo_rules`; `crates/blaze/tests/repo_contents_cache_regular_file_test.rs`.
- Whole files at the commit: `blaze_remote/src/util/virtual_thread_executor.rs`,
  `combined_cache.rs` (executor parts), `bazel_output_service.rs` (the three methods),
  `blaze_runtime/src/bazel_modules.rs` (`before_command`, `after_command`), `dispatcher.rs`
  (early returns), `bugreport.rs` (`leave_command_try`), `blaze_repo_rules/src/setup.rs`,
  `blaze_client/src/blaze.rs` (`prepare_environment_for_jvm` and its callers),
  `blaze_client/src/startup_options.rs:1178-1201`.
- Java at the pin: `BlazeCommandDispatcher.java` (:486-899), `BazelRepositoryModule.java`
  (:276-742), `LocalRepoContentsCache.java`, `CombinedCache.java`, `Utils.java`,
  `BazelOutputService.java`, `UrlRewriter.java`, `BuildTool.java` (:523-548),
  `TestActionContext.java`, all 78 `catch (IOException` sites under `lib/remote` (by script, then
  by reading the ones the script flagged); `blaze.cc` :1328-1402.
- Records (by counts, names, order and printed result strings only):
  `work/server-5/probe-p1/oracle.txt` (2364ede33606), `oracle-p1b` (51feb02495b4), `oracle-p2`
  (e1411bf806c8), `oracle-p2b` (836d5a17d1f2); `work/remote-9/jdk-thread-per-task/record.txt`;
  `work/remote-9/` `cred-probe-oracle-1223.out` (cbc27ed9f335), `…-400.out` (b1445c4e270a),
  `transport-probe-oracle-1223.out` (c968269f0a3d), `…-gdch.out` (7b516abe5847),
  `gauth-probe-oracle-1223-noaud.out` (a14a75a0d59d), `…-execstart.out` (012e996e6c74).
  No key or certificate under `work/remote-9/` was opened.

## What was not read

- `blaze_network` (no change in the range), `blaze_client` and `blaze_server` beyond grep (client
  unchanged in the range; server one comment line), `blaze_bes` and `blaze_bzlmod_model` beyond
  the diff stat, `Cargo.toml` changes, the try-swap logs under `work/try-swap-test/`.
- The pre-existing bodies of files outside the diff hunks, except where an item asked (item 4
  audit, item 6).
- No test was run; every statement about a test is from its text.

## Item 1: se-c landing (holds)

`crates/blaze_runtime/src/bazel_modules.rs` `before_command` (~:738-915) against
`bazel/BazelRepositoryModule.java:276-681`:

- Order as Java: timeout-scale warning (:310-322), `repositoryCache.setPath` (:323), repo contents
  cache path (:336), resolve and inside-workspace checks (:338-401, in
  `setup::check_repo_contents_cache_path`, which clears the path before the main-repo exception as
  Java :392), `acquireSharedLock` and the idle task (:403-419), netrc, downloader config and
  credential helper (:421-478, in `setup::prepare_command_downloads`; the credential helper error
  goes to the module environment's `exit` and returns, as Java :471-478), symlinks (:560-616),
  registries and mirrors (:618-652).
- Exit 37 on `--repository_cache=<regular file>` and on the repo contents cache below a regular
  file: the expectation of `crates/blaze/tests/repo_contents_cache_regular_file_test.rs` agrees
  with record `probe-p1/oracle.txt` (info, query, build each exit 37, the "could not resolve repo
  contents cache path" line, then the client's "Server terminated abruptly" line; shutdown exit 0).
  Bad downloader config exit 2 agrees with `oracle-p1b`; the workspace-outside case (exit 37,
  `java.lang.NullPointerException` without message) and the two-line exit 2 agree with `oracle-p2`
  and `oracle-p2b`.
- `after_command`: `is_enabled()` then `release_shared_lock()`, whose `check_state!` panics when
  the lock is not held (`blaze_repo_fetch/src/cache/local_repo_contents_cache.rs` ~:186), as
  `LocalRepoContentsCache.java:194`.
- Placement: `dispatcher.rs:1133 after_command_on_early_exit` calls
  `bugreport::leave_command_try()` (`bugreport.rs:908`) first, so a panic in an early-return
  `afterCommand` is not caught by the command's crash handler; it leaves like Java's `finally`
  (`BlazeCommandDispatcher.java:869-899`, call at :885) outside the `catch` (:862). Six call sites
  (:629, :779, :829, :924, :950, :991).
- `setup.rs` ~:599 `panic!("NullPointerException")` ports the crash of `UrlRewriter.java:104`; the
  record (`oracle-p2`) holds it. Accepted form, not a finding.

Listed under item 1: F5 (known), F13, F14.

## Item 2: thread-per-task executor of the combined cache

`crates/blaze_remote/src/util/virtual_thread_executor.rs` (new) and `combined_cache.rs` (:611-637
upload, :858-880 download, :1112 shutdown in deallocate after the disk client's close as
`CombinedCache.java:859`, :1178 `await_termination` as :886, :1187 `shutdown_now` as :894).

Against the JDK record: rejection after shutdown and after shutdownNow for submit and execute,
plain and decorated, is a `RejectedExecutionException` with a null message; thread names count
from 0 (`probe-0,probe-1,probe-2`); `awaitTermination` false, false, true; an interrupted sleeping
task ends with `InterruptedException` and its `get` with `ExecutionException`. The port agrees with
each line.

Deviations: the declared one (PORT note: a task runs only while its caller polls it; dropping the
future ends it, about Java's `cancel(true)`), F2 and F6.

## Item 3: Google credentials texts (G4d, G4e)

Texts with a record of a run (hits by grep in the named record):

| Text (printed result string) | Record | Hits |
|---|---|---|
| `Failed to init auth credentials: null` | gauth…-noaud | 2 |
| token endpoint 500 text of `GoogleAuthException` | cred-probe-oracle-1223 | 6 |
| token endpoint 400 text | cred-probe…-400 | 1 |
| `Connection refused` | cred-probe-oracle-1223 | 7 |
| `iss: ` | cred-probe (13), -400 (1) | 14 |
| `Failed computing credential metadata` | transport…-gdch | 1 |
| GDCH `NullPointerException` text (`google_credentials.rs` ~:1169) | transport…-gdch | 1 |
| `Exec failed, error` | gauth…-execstart | 4 |
| UNAVAILABLE: 6 calls; UNAUTHENTICATED: 1 call | cred-probe, -400 | counts |

Texts **without** a record of a run (every one found):

- T1 `"Credentials failed to obtain metadata"`, `grpc/channel.rs:780`, asserted in
  `tests/remote_server_capabilities_test.rs:762`. Found only in `work/remote-9/G3/NOTE.md`, in no
  run record. (F7)
- T2 the `com.google.api.client.http.HttpResponseException: ` prefix at the two new
  `GoogleAuthException` sites: ComputeEngine 503 (`google_credentials.rs` ~:1528-1538) and
  UserCredentials (~:3619-3636). No hit in any `*.txt` or `*.out` under `work/remote-9/`. Their
  retryability and `TOKEN_ENDPOINT_RETRYABLE_STATUS_CODES = [500, 503, 408, 429]` (:47) come from
  the library's source; the records cover 500, 400 and a refused connection, for service accounts
  only. (F8)
- T3 the NUL-in-command start failure keeps the Rust standard library's message
  (`google_credentials.rs` ~:1947, `blaze_runtime/src/runtime.rs` ~:1711; marked "PORT: not ported
  yet … no oracle record holds its text"). (F10, F15)
- T4 the class name of the no-audience failure (`java.lang.NullPointerException` in the in-file
  test); the record shows only `null`. (F8)
- T5 `logging_interceptor_test` `blaze_only_credential_helper_failure_is_logged_with_its_class`;
  the test says itself that it is not oracle-checked. (F8)
- T6 `logging/logging_interceptor.rs` ~:239, transport causes keep the port's text ("PORT: not
  ported yet (2026-12-23 …)"). (F11)

## Item 4: interruptions carried in `io::Result`

Method: every `catch (IOException` under `lib/remote` at the pin (78) was matched to its Rust
site; for each, whether the Java method lets `InterruptedException` pass and whether the Rust
checks `is_interrupted` before turning the error into a message or an exit.

Sites where Java lets it pass and the port makes an ordinary failure:

- `bazel_output_service.rs:411` `start_build` (Java `BazelOutputService.java:244`): F1.
- `bazel_output_service.rs:535` `finalize_build` (Java :378): F1.
- `bazel_output_service.rs:682-686` `clean`, through `java_to_string` (Java :737): F1.
  The file holds no `is_interrupted` at all.
- `combined_cache.rs` after `shutdown_now`: the task's `errors::interrupted()` reaches callers as
  an `io::Error` that `java_to_string` prints as an `IOException` (F6, text and class).
- `byte_stream_build_event_artifact_uploader.rs:542`: `java_to_string(&e)` of an interrupted
  upload prints an `IOException` (F6).
- `logging/logging_interceptor.rs:237`: an `io::Error` cause through `java_to_string` (F6).
- `authandtls/google_credentials.rs` ~:4170-4180 `get_request_metadata_as_thrown` wraps any other
  failure as `IOException`, so the kind is lost; I could not show an interrupt reaches it (F6).

Sites that check it correctly: `remote_spawn_runner.rs` :452, :650, :818; `remote_spawn_cache.rs`
:172; `remote_repo_contents_cache_impl.rs` :106, :696, :739;
`remote_important_output_handler.rs` :282; `remote_execution_service.rs` :855-856, :1992;
`util/utils.rs` :510-521, :761, :812; `disk_cache_garbage_collector_idle_task.rs` `run`;
`remote_module.rs` :1613. `RemoteModule.java` has no `InterruptedException`.

No further behavioural site was found.

## Item 5: unported paths under another name

Found: F3, F9, F12 (rows missing), F10, F11 (marked honestly). Checked and not findings:
`blaze_packages/src/exceptions.rs DetailedExitCode::from_util` panics for the Spawn, Crash and
IncludeScanning extra fields (root's ruling, decisions 12:36 (3)); `.expect` invariants in
`bazel_modules.rs` (:1181) and `commands/query.rs` (Java dereferences without a check at the same
places); `http_cache_client.rs:1211` (unchanged form); `package_piece.rs` (the semaphore claim
agrees with `PackageFactory.java:500` and `StarlarkNativeModule.java:101, :815, :833`);
`GlobberError::Io` now carries the exception class.

## Item 6: confirm or correct

- (a) **Confirmed.** `prepare_environment_for_jvm` is ported (`blaze_client/src/blaze.rs:2668`,
  marker `blaze.cc:1328`; the C++ function spans :1328-1402) and applied on the daemon and exec
  paths (:1653, :2087). In-process it is computed and dropped (`let _env = …` at :1729-1731 and
  :2101-2103, each with a PORT comment). No row in `docs/not-ported.md`. (F4)
- (b) **Corrected.** The refusal exists (`blaze_client/src/startup_options.rs:1178-1201`
  `unported_host_jvm_arg_error`, text "blaze: not ported yet: …"), but `docs/not-ported.md` at the
  commit has **no** row for it: `trustStore` and `keyStore` have 0 hits in the file; the one
  `javax.net` hit (line 69) is the NTLM row. The same function also refuses
  `-DBAZEL_TRACK_SOURCE_DIRECTORIES`, also without a row. Decisions 16:18 (4)(d) says the row is
  owed by server-5. (F3)

## Findings

### S1

**F1 (S1, blocking, known).** `crates/blaze_remote/src/bazel_output_service.rs:411`, `:535`,
`:682-686`. `start_build`, `finalize_build` and `clean` turn every `io::Error`, an interruption
included, into the method's ordinary failure ("StartBuild failed: …" and the like, an
`AbruptExitException` or a failed clean). Java: `BazelOutputService.java:244`, `:378`, `:737`
catch `IOException` only and declare `InterruptedException`, which passes. Effect: an interrupted
build ends with the output service's failure code and message instead of the interrupt's. Not
changed in the range; present at the commit.

**F4 (S1, blocking, known; also an unported path without a row).**
`crates/blaze_client/src/blaze.rs:1729-1731`, `:2101-2103`. The in-process server (the default
mode) runs with the client's environment as it is; the result of `prepare_environment_for_jvm` is
dropped. C++: `blaze.cc:1328-1402 PrepareEnvironmentForJvm`, called before the server starts.
Effect: variables the C++ client unsets or sets for the server (and so what actions and repository
rules read from the server's environment) differ. No row in `docs/not-ported.md`.

**F5 (S1, known, owed, not counted as blocking).** Without an output user root the default
repository cache path is not set (se-c2). `bazel_modules.rs` `before_command`, Java
`BazelRepositoryModule.java:323-335`. Recorded with its owner in decisions 2026-12-23 16:18 (5);
I list it so the count is whole and do not block on a ruling root has already written down.

### S2

**F2 (S2, blocking).** `crates/blaze_remote/src/combined_cache.rs` ~:861-866 (download) and
:611-637 (upload). After the cache is released, a submit is refused; the port returns the
`RejectedExecutionException` as the `io::Error` of the download or upload ("PORT: here it is the
error of the download"). Java: the exception is unchecked; `CombinedCache.java` submits without a
catch and `Utils.java:117` (`getFromFuture`, the unchecked rethrow) lets it leave as a crash. An
unchecked exception is turned into an ordinary failure that callers may catch, retry or report as
a cache miss. Masked today because nothing submits after release. The test
`blaze_only_chunked_download_after_release_is_refused` asserts the port's form, so the expectation
is Blaze's.

**F3 (S2, blocking).** `crates/blaze_client/src/startup_options.rs:1178-1201`. Host JVM arguments
`-Djavax.net.ssl.trustStore*`, `-Djavax.net.ssl.keyStore*` and `-DBAZEL_TRACK_SOURCE_DIRECTORIES`
are refused with "blaze: not ported yet: …" and have no row in `docs/not-ported.md` (0 hits for
`trustStore`, `keyStore`, `BAZEL_TRACK_SOURCE_DIRECTORIES`). Java and C++ accept them
(`startup_options.cc` passes host JVM arguments through). The code is honest; the list is not,
so the refusal is uncounted in every denominator. Fix is the row (or the port).

**F6 (S2, text and class only, listed).** Interruptions printed as `java.io.IOException:
interrupted` by `java_to_string`: `combined_cache.rs` after `shutdown_now`
(`virtual_thread_executor.rs` tasks), `byte_stream_build_event_artifact_uploader.rs:542`,
`logging/logging_interceptor.rs:237`, `google_credentials.rs` ~:4170-4180. Java prints
`java.lang.InterruptedException` or does not reach the print. No behaviour difference shown.

**F7 (S2, expectation without a record, text only, listed).** `grpc/channel.rs:780`
`"Credentials failed to obtain metadata"` and its assertion in
`tests/remote_server_capabilities_test.rs:762` come from the library's source (noted in
`work/remote-9/G3/NOTE.md`), not from a run. Item 3 asks that each text come from a record.

**F8 (S2, values from library source without a record, listed).** The
`HttpResponseException` prefix at the ComputeEngine 503 and UserCredentials sites
(`google_credentials.rs` ~:1528-1538, ~:3619-3636), the retryable status list (:47) for anything
but service-account 500, the class name of the no-audience failure, and the credential-helper
failure's logged class (`logging_interceptor_test`). The retryable list decides UNAVAILABLE
against UNAUTHENTICATED and so the retry count; for 503, 408, 429 and for ComputeEngine and
UserCredentials that is not yet measured. Not shown wrong; needs a record each.

### S3

**F9.** `crates/blaze_runtime/src/commands/build.rs` "PORT: not ported, dead at the pin:
exclusive-test warning". The claim holds (`TestActionContext.java:96`, `:107` are the only
definitions; `BuildTool.java:523-548` is the reader), but `docs/not-ported.md` has no row
(0 hits for "exclusive").

**F10.** NUL in a command: `google_credentials.rs` ~:1947, `blaze_runtime/src/runtime.rs` ~:1711
keep the standard library's message, marked not ported.

**F11.** `logging/logging_interceptor.rs` ~:239: transport causes keep the port's text, marked
not ported (Java `LoggingInterceptor.java:176-181`, the cause's `toString`).

**F12.** In-process environment (F4) and the three host JVM arguments (F3) are four rows owed in
`docs/not-ported.md`; counted once here as the list's defect.

### S4

**F13.** `crates/blaze/tests/repo_contents_cache_regular_file_test.rs` accepts "Socket closed"
besides the record's "recvmsg:Connection reset by peer"; wider than the record.

**F14.** `BlazeCommandDispatcher.java:495` logs "Error in %s" with the cause for a module whose
`beforeCommand` fails; no such server-log line in the Rust loop.

**F15.** Stale PORT notes at the two NUL sites (F10): decisions 16:44 (c) says a JDK-run record
(e23547d4) holds the text and the sites move to `blaze_shell`.

**F16.** `google_credentials.rs` in-file test (~:4835) says the `newGoogleCredentialsFromFile`
text "waits for an oracle record"; the record exists (noaud).

**F17.** `blaze_repo_rules/src/setup.rs`: the `COMMAND_DOWNLOADS` slot keyed by output base is a
Blaze-only carrier; it is marked, and its test is `command_downloads_slot_test.rs`. Noted only.

**F18.** `virtual_thread_executor.rs`: the poll-driven task model (PORT note) should say in one
line which Java-visible orderings it cannot reproduce (a task that Java would finish after its
caller gave up).

## Re-check asked for

F1: `is_interrupted` passed through at the three sites, with a test per site whose expectation is
the Java path. F2: the rejection leaves as the crash form (`JavaRuntimeException` or panic, as
the crate does elsewhere for unchecked exceptions), and the test's expectation changes with it.
F3 and F4: the rows in `docs/not-ported.md`, or the port; for F4 the row does not remove the S1,
it makes it counted.
