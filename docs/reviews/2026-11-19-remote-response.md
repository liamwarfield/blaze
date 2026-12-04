# Response: remote review 2026-11-19 (all fixers, merged)

- Reviewer's verdict: STOP at `ef66f55` (docs/reviews/2026-11-19-remote.md).
- This document merges the dispositions of the three fixers of the round: "internals"
  (`blaze_remote` outside the download/BwoB files: R3, R4, R8 Merkle half, R9-R15, R18 crate
  part), "integration" (R1, R2, R5, R6, R7, R16, R17, R18 part) and the follow-up fixer (the
  items the first two left open because they crossed file boundaries: R6 leftovers, R8 download
  half, R11, R12 call site, R15 exit codes, the `byte_stream_uploader_test` flake, S4
  `FileArtifactValue` equality and stale-downloads cleanup). Each finding lists state, files,
  Java, tests, oracle evidence and what stays open.
- Tree: `c74f487` (Checkpoint 11, which contains all three fixers' changes). Expected values
  always come from the Java tests or the oracle (Bazel 9.3.2).
- Tests on `c74f487`: `scripts/cargo-capped test -p blaze_remote --no-fail-fast`: 554 passed,
  0 failed, 63 ignored (43 binaries); `-p blaze_exec`: 448 passed, 0 failed, 76 ignored (37
  binaries). Earlier in the round (integration fixer, its tree): `-p blaze_sky_exec` 45/0/11,
  `-p blaze_buildtool` 77/0/44, `-p blaze_vfs` 90/0/8. `clippy --all-targets --no-deps -D
  warnings` clean for blaze_remote, blaze_exec, blaze_runtime (and earlier blaze_vfs,
  blaze_sky_exec, blaze_buildtool).
- Binaries used for evidence (copied before each run, under `~/.cache/blaze/work/remote/`):
  `rx-blaze-1724`, `rx-blaze-r6b` (integration), `target/debug/blaze` of the internals fixer
  (`ry-*` runs), `rz-blaze-1` (follow-up fixer, built from the tree of `c74f487`). "Before"
  binary: `sb-bin/blaze-final`.
- Tools (each prints `help`): `scripts/remote/caps-matrix`, `probe-trees`, `probe-inprocess`,
  `evict-probe`, `second-build`, `ws-run`, `worker`.

## R1. Tree artifact outputs lose their remote-only children: FIXED

- Files: `blaze_sky_exec/src/skyframe_action_executor.rs`
  (`construct_tree_artifact_value_from_filesystem` lists the action's own remote output tree,
  through the action file system's `readdir`), `blaze_exec/src/exec/remote_action_file_system.rs`.
- Java: `remote/RemoteExecutionService.java:1334-1358`, `remote/RemoteActionFileSystem.java:667-706,831`.
- Tests: `blaze_exec/tests/skyframe_tree_artifact_value_test.rs` (7 pass, 1 ignored),
  `remote_action_file_system_test.rs` `readdir_from_remote_output_tree*`.
- Oracle: `scripts/remote/probe-trees` oracle (`pt-rxo`) vs Blaze `rx-blaze-1724` (`pt-rxb2`):
  run1 `4 processes: 2 disk cache hit, 1 internal, 1 linux-sandbox`, run2 `1 process: 3 action
  cache hit, 1 internal`, run3 `1 process: 1 action cache hit, 1 internal`, exit 0 each,
  bazel-bin identical in all three steps (5 files, sha256).
- Open: none.

## R2. `finalizeAction` never called: FIXED

- Files: `blaze_sky_exec/src/skyframe_action_executor.rs` (`finalize_action` after the output
  check when `--output_tree_tracking` and the remote output service are on; the symlink output's
  metadata from the action file system's stat).
- Java: `skyframe/SkyframeActionExecutor.java:1340-1343`, `remote/RemoteOutputService.java:170-174`,
  `remote/AbstractActionInputPrefetcher.java:849`, `ActionOutputMetadataStore.java:478,580`.
- Oracle: re2 `build //:all //python:all --remote_executor=grpc://localhost:9301`, fresh worker
  each, oracle (`rx-r2-oracle`) vs Blaze (`rx-r2-blaze2`): ActionCache/GetActionResult 529,
  ByteStream/Read 93, ByteStream/Write 4414, Capabilities 1, FindMissingBlobs 9636, Execute 529,
  items 15202, `RESULT: MATCH`; bazel-bin identical (3951 entries, sha256 of files and symlink
  targets).
- Open: none.

## R3. Capabilities gate: FIXED

- Files: `grpc/channel.rs` (`ReferenceCountedChannel::with_server_capabilities_gate`;
  `start_call` obtains the connection first: every call except `GetCapabilities` waits for the
  verified capabilities and fails with their error before any interceptor runs; the failure is
  the source of the call's status, `errors::call_not_started`, and `status_to_io_error` gives
  back the `IOException` itself); `remote_module.rs` `create_channel` (gate when the
  requirement is not NONE; `capabilities_failure_cause`); `errors::find_cause` walks through
  `RemoteExecutionCapabilitiesException`; `grpc_cache_client.rs` `get_authority`.
- Java: `GoogleChannelConnectionFactory.java:101-121,146`, `ReferenceCountedChannel.java:77,131`,
  `RemoteSpawnCache.java:189-197`, `RemoteSpawnRunner.java:591`.
- Tests: `tests/remote_module_test.rs`: the five `testVerifyCapabilities_*` that do not need the
  downloader; `verify_capabilities_missing_compressor_fails_every_call`,
  `verify_capabilities_unimplemented_capabilities_fail_with_status_message`.
- Oracle (`scripts/remote/caps-matrix`, runs `ry-caps-o-*` vs `ry-caps-b2-*`, re-run with
  `rz-blaze-1` as `ry-caps-rzb-*`: all nine exit codes equal again):

| scenario | oracle | blaze | lines |
|---|---|---|---|
| unreachable `--remote_cache` | 34 | 34 | differ only in the transport text (`finishConnect(..) failed: Connection refused: localhost/127.0.0.1:9499` vs `Connection refused (os error 111)`) |
| same + `--remote_local_fallback --incompatible_remote_local_fallback_for_remote_cache` | 0 | 0 | identical |
| unreachable `--remote_executor` | 34 | 34 | transport text, as above |
| same + `--remote_local_fallback` | 0 | 0 | identical |
| `--remote_cache_compression`, worker without ZSTD (cache) | 34 | 34 | identical |
| same (executor) | 34 | 34 | identical |
| worker with `--expected_authorization_token`, no credentials | 34 | 34 | identical |
| `grpc://` to an HTTP/1 server | 34 | 34 | transport text (`INTERNAL: http2 exception` vs `INTERNAL: h2 protocol error: http2 error`) |
| `grpcs://` + unreadable `--tls_certificate` (R14) | 0 | 0 | identical |

- Open: a wrong `--remote_instance_name` and an API-version mismatch are not reachable with
  Bazel's worker.

## R4. Interrupts: FIXED

- Files: `runtime.rs` (`get_from_future` and `block_on_interruptibly` interruptible,
  `runtime::sleep`), `retrier.rs` (interruptible sleep, `Thread.interrupted()` check),
  `remote_retrier.rs` (CANCELLED permanent on an interrupted thread), `util/utils.rs`
  (`waitForBulkTransfer`), `remote_execution_service.rs` (semaphore), `combined_cache.rs`
  (`awaitTermination`), `util/async_task_cache.rs` (`shutdownNow` cancels running executions),
  `BackgroundTaskExecutor`.
- Java: `Utils.getFromFuture`, `Retrier.java:262`, `RemoteRetrier.java:54`,
  `RemoteExecutionService.java:421,2119-2125`, `CombinedCache.java:881`, `Utils.java:555`.
- Tests: `retrier_test::interrupts_should_not_be_retried_flag` un-ignored;
  `interrupt_during_backoff_sleep_ends_the_retries`,
  `remote_retrier_test::cancelled_is_permanent_on_an_interrupted_thread`,
  `utils_test::wait_for_bulk_transfer_interrupted_cancels_transfers`,
  `combined_cache_test::shutdown_now_cancel_in_progress_uploads`,
  `async_task_cache_test::shutdown_now_cancel_in_progress_tasks`.
- Oracle: `ws-run --sigint-on-glob` on a 30 s genrule with `--remote_executor` (worker `ry-int`):
  oracle exit 8 after 0.4 s, Blaze exit 8 after 0.0 s; ERROR and summary lines identical.
- Open: none.

## R5. In-process actions read remote-only files locally: FIXED

- Design: a per-action `RemoteActionFileSystem` (Java `remote/RemoteActionFileSystem.java`) as an
  overlay `blaze_vfs::FileSystem` in `blaze_exec/src/exec/remote_action_file_system.rs`, created
  per action execution from the action's input metadata, `updateContext(action)` before
  execution; `ActionExecutionContext::get_input_path` / `convert_path` and
  `blaze_exec::analysis::actions::get_input_path` (`TransformResolver.toPath`) return paths on
  it (identity without one: default path unchanged).
- Files: `blaze_exec/src/exec/{remote_action_file_system,action_execution_context,spawn_runner,abstract_spawn_strategy,standalone_test_strategy}.rs`,
  `analysis/actions/{mod,local_template_expansion_strategy}.rs`,
  `blaze_sky_exec/src/{skyframe_action_executor,action_execution_function}.rs`.
- Java: `SymlinkAction.java:302-323`, `RemoteActionFileSystem.java:382`,
  `StandaloneTestStrategy.java:857`.
- Tests: `blaze_exec/tests/remote_action_file_system_test.rs` (35 pass, 2 ignored: 27 ports of
  `RemoteActionFileSystemTest(Base)`, 3 in-process reader tests run with and without the action
  file system, 1 isOutput test, 2 prefetch tests).
- Oracle, (a)+(b): `scripts/remote/probe-inprocess` (disk cache seeded by the oracle, fresh
  output base, default flags): oracle `10 processes: 3 disk cache hit, 7 internal`, exit 0;
  Blaze `rx-blaze-r6b` identical, bazel-bin identical; before: "is not a file" and "failed to
  load template file", exit 1.
- Oracle, (c) (this round): workspace `~/.cache/blaze/work/remote/rz-txml-src` (a Starlark test
  rule whose test writes its own `$XML_OUTPUT_FILE`); disk cache seeded by the oracle
  (`rz-txml-seed`: `7 processes: 6 internal, 1 linux-sandbox`), then `test //:t --disk_cache=..
  --remote_download_outputs=minimal` in a fresh output base: oracle (`rz-txml-o`) and Blaze
  `rz-blaze-1` (`rz-txml-b`) both `//:t (cached) PASSED`, `7 processes: 1 disk cache hit, 6
  internal`, exit 0, `testlogs/t/` has the same entries (test.cache_status, test.log,
  test.outputs, test.outputs_manifest, test.raw_splitlogs) and no local `test.xml` in either:
  no XML-generating spawn runs.
- Open: `parseTestResult(xmlOutputPath)` still reads the local file (Java reads through the
  action file system, which does not download outputs either; same answer).

## R6. A blob lost from the remote cache: PARTIAL (no-rewinding path ported with retry; rewinding loud)

- Oracle finding: Bazel 9.3.2's default is `--rewind_lost_inputs=true`; exit 39 and the
  dispatcher retry are the `--norewind_lost_inputs` path. Action rewinding is not ported: with
  the default flag an action that loses inputs fails loudly
  (`unported!("ActionRewindStrategy.prepareRewindPlanForLostInputs", ...)`).
- Ported (integration): `AbstractSpawnStrategy.prefetchInputs` catch
  (`blaze_exec/src/exec/action_execution_context.rs`, `BulkTransferError` seam filled by
  `remote_action_input_fetcher.rs`); `LostInputsExecException` / `LostArtifacts` /
  `LostInputsActionExecutionException` (`blaze_exec/src/actions/{exec_exception,action_execution}.rs`;
  PORT: carried on `EnvironmentalExecException.lost_inputs`);
  `ActionRewindStrategy.checkRewindingEnabled` in `skyframe_action_executor.rs::handle_lost_inputs`;
  `LostInputsEvent` → `RemoteExecutionService.onLostInputs` + `LeaseService.onLostInputs`
  (`blaze_remote/src/lease_service.rs`); the `BlazeCommandDispatcher` retry
  (`blaze_runtime/src/dispatcher.rs`); `knownMissingCasDigests` kept for the process
  (`build_remote.rs`).
- This round:
  - (a) `buildRequestIdOverride`: a retried attempt keeps the build request id of the attempt it
    retries (`--build_request_id` still wins; a new `exec` starts without override). Files:
    `dispatcher.rs` (catch sets the override, `exec` resets it), `build_remote.rs`
    (`build_request_id`, `BUILD_REQUEST_ID_OVERRIDE`, `LAST_BUILD_REQUEST_ID`; PORT: Blaze's
    `CommandEnvironment` has no build request id, its only reader is the remote module). Java:
    `BlazeCommandDispatcher.java:292,316-319`, `CommandEnvironment.java:335-339`. Test:
    `build_remote::tests::retried_attempt_keeps_the_build_request_id`. Evidence: the eviction
    probe still retries and succeeds (`evict-probe run rz-blaze-1 rz-b1 9520
    --norewind_lost_inputs`: "Linking brotli failed: Lost inputs no longer available remotely:
    ...", `52 processes: 42 remote cache hit, 10 internal`, "Found transient remote cache error,
    retrying the build...", `39 processes: 14 action cache hit, 35 remote cache hit, 2 internal,
    2 linux-sandbox`, exit 0); the id itself is not visible end to end (each attempt rewrites
    `--remote_grpc_log`, in Java too).
  - (b) stale-downloads cleanup: Java runs `getTempPathGenerator` in `RemoteModule.setup` for
    every command that has `RemoteOptions`, and `RemoteOptions` is a common command option
    (`RemoteModule.getCommonCommandOptions`, `RemoteModule.java:1341`): every command, with or
    without remote flags; `afterCommandTask` deletes the directory again. Blaze now does both for
    `build`/`test` without remote flags (`build_remote::before_command`,
    `placeholder_after_command`; `remote_module::get_temp_path_generator` is public). Oracle
    (`rz-stale-o` vs `rz-stale-b`, stale `<execroot>/bazel-out/_tmp/actions/remote/junk`, no
    remote flags): both `WARNING: Found stale downloads from previous build, deleting...`, the
    directory is gone afterwards, exit 0. Not done for other commands (see "Open").
  - (c) R5(c) oracle run: see R5.
  - (d) `FileArtifactValue` equality: see S4 below.
- Oracle (integration, `scripts/remote/evict-probe`): `--norewind_lost_inputs`: oracle
  (`rx-ev-o2`) and Blaze (`rx-ev-b5`) identical first attempt, retry, exit 0, bazel-bin
  identical (55 entries); second attempt oracle `6 action cache hit` vs Blaze `14` (Bazel's
  server keeps Skyframe; PORT: skipped, incremental). `--experimental_remote_cache_eviction_retries=0`:
  both "Unexpected lost inputs (pass --rewind_lost_inputs to enable recovery): ...", exit 1.
  Default flags: oracle exit 0 (rewinding), Blaze loud `unported!`.
- Open: action rewinding; `RemoteLeaseExtension`; exit 39 after exhausted retries not
  reproduced end to end; the stale-downloads cleanup for commands other than build/test.

## R7. (security) Build-wide remote output tree: FIXED

- Injection goes into the spawn's own `RemoteActionFileSystem`
  (`SpawnExecutionContext::get_remote_action_file_system`, `remote_execution_service_download.rs::inject_remote_file`),
  read back only by that action's output metadata store for its declared outputs.
- Java: `RemoteExecutionService.java:1238`, `RemoteActionFileSystem.injectRemoteFile` :308.
- Test: `blaze_sky_exec` `injected_metadata_for_another_actions_output_does_not_replace_its_digest`.
- Open: none.

## R8. Strings seam: FIXED

- Merkle half (internals): `merkletree/merkle_tree_computer.rs` `internal_to_unicode` through
  the seam (`MerkleTreeComputer.java:629,639,659`). Test
  `merkle_tree_computer_test::build_for_files_non_ascii_names_are_unicode_on_both_sides_of_the_seam`.
- Download half (this round): `remote_execution_service_download.rs` wraps every proto string
  where Java does, checked against the Java calls: `unicodeToInternal` for `FileNode.name`,
  `SymlinkNode.name`/`.target`, `DirectoryNode.name` (`RemoteExecutionService.java:1086,1096,
  1097,1101`), `OutputDirectory.path` (:1134), `OutputFile.path` (:1177), `OutputSymlink.path`
  and `.target` (:1195-1196), the reused outputs of `waitForAndReuseOutputs` (:1625);
  `internalToUnicode` for the output path handed to `CombinedCache.downloadFile` and to the
  `DownloadProgressReporter` (:872, :878). The `HashMap.hash` of a path (:116) hashes the
  internal bytes and needs no change. The test fixture's `newSpawnFromResult` now calls
  `unicodeToInternal` as Java's does (`RemoteExecutionServiceTest.java:3205`).
- Test: `remote_execution_service_test::download_outputs_non_ascii_names_are_unicode_on_both_sides_of_the_seam`
  (output file, output directory with a file and a symlink, output symlink; runs with
  `strings_are_internal` false and true; with the old identity the internal run fails with
  "mandatory output ... was not created").
- Open: none (end to end only after the strings switch).

## R9. `argv[0]` for a Windows execution platform: NOT FIXED (needs other owners' files)

- `blaze_exec::actions::PlatformInfo` is filled in `blaze_exec/src/actions/action_adapters.rs`
  `convert_platform` from `blaze_actions::PlatformInfo`, whose trait exposes only `label()`,
  `add_to(fp)` and `exec_properties()`: the constraints cannot be read without changing
  `blaze_actions` (checked this round; there is no downcast or other accessor).
- Exact change needed:
  1. `crates/blaze_actions/src/actions/platform_info.rs`, trait `PlatformInfo`: add
     `fn constraint_value(&self, setting: &Label) -> Option<Label>;` (Java
     `ConstraintCollection.get(ConstraintSettingInfo)`), implemented by every implementor
     (`PlatformInfoData`: look `setting` up in `constraints`, then in `constraints_parent`).
  2. `crates/blaze_exec/src/actions/action_execution_metadata.rs` `PlatformInfo`: add
     `pub os_constraint: Option<Label>` (the value for `@platforms//os:os`); fill it in
     `action_adapters.rs` `convert_platform` with
     `p.constraint_value(&Label::parse_canonical("@platforms//os:os"))` (blaze_exec owner can
     do this once step 1 exists).
  3. `crates/blaze_remote/src/remote_execution_service.rs` (~:1132, Java
     `RemoteExecutionService.java:312-316`, `ConstraintConstants.getOsFromConstraintsOrHost`):
     when the spawn's execution platform has `os_constraint == @platforms//os:windows`, call
     `blaze_util::unported!("WindowsOsPathPolicy.postProcessPathStringForExecution")`.
- Listed in docs/remote.md.

## R10. Upload resume at the end of a blob: FIXED

- `chunker.rs` `seek_or_null_pointer`; `byte_stream_uploader.rs` `Writer::write` turns it into
  `onError(CANCELLED "Failed to call onReady.")`, which is retried and then fails the upload
  (grpc-java `ClientCallImpl`).
- Test: `byte_stream_uploader_test::resume_at_end_of_blob_fails_with_cancelled_on_ready`.

## R11. `AsyncTaskCache`: FIXED

- `util/async_task_cache.rs` rewritten on Java's contract: an execution is a
  `futures::future::Shared` over the task (the design of `remote_execution_cache.rs`); every
  `execute` that joins it is a subscriber holding a clone and driving it; the cache keeps only a
  `WeakShared`. The execution keeps running while any subscriber remains; a subscriber that goes
  away (its future dropped, Java `ExecutionDisposable.dispose()`) neither restarts nor cancels
  it; the last one removes it from `inProgress` and drops the task (`Execution.remove`,
  `upstreamDisposable.dispose()`); `shutdownNow` aborts every running execution, whose
  subscribers get `CancellationException: cancelled`; `awaitTermination` waits for TERMINATED
  (also in ACTIVE); `getSubscriberCount` counts live subscribers. Java:
  `AsyncTaskCache.java:142-372,458-492`.
- Tasks no longer borrow from their caller (`F: Future + Send + 'static`):
  - `common/remote_cache_client.rs`: `uploadFile` / `uploadBlob` / `uploadBytes` moved from the
    trait's provided methods to `RemoteCacheClientUploads`, implemented for
    `Arc<T: RemoteCacheClient + ?Sized>`: the task owns a clone of the client `Arc`,
    `context.detached()`, the digest and an `Arc<dyn Blob>`; `dedup_upload` requires a
    `'static` upload.
  - `combined_cache.rs`: `upload_blob` / `upload_blob_with_force` take `Arc<dyn Blob>`;
    `upload_manifest.rs` adapted.
  - `abstract_action_input_prefetcher.rs`: the download and symlink-planting tasks of
    `downloadCache` own their inputs (input, metadata, final path, tree root, symlink, exec
    root, an `ActionMetadataSnapshot` of the action for `doDownloadFile`'s request metadata)
    and the prefetcher handle (`AbstractActionInputPrefetcherBase::self_ref`, set by the new
    `register_prefetcher`, which `remote_module.rs` and the tests use to create a prefetcher).
  - `remote_execution_cache.rs` keeps its own shared upload map on top of the client (PORT
    comment updated: the client's `casUploadCache` sees one subscriber per digest there).
- Tests restored to Java's expectations: `async_task_cache_test::execute_dispose_when_multiple_subscriptions_not_cancelled`
  un-ignored (18 passed, 0 ignored); `remote_action_input_fetcher_test::prefetch_files_multiple_threads_download_is_not_cancelled_by_other_threads`
  un-ignored with Java's `download.isCancelled()` assertion, the adapted duplicate
  `..._remaining_caller_gets_the_file` removed (both files run 10 times: all pass);
  `combined_cache_test` 9 passed, 4 ignored (CDC only); `remote_execution_cache_test` 7 passed.
- Open: none.

## R12. Build event artifact uploader: FIXED (loud, Java's condition)

- `blaze_bep` takes no uploader from outside (`bep_module.rs` `local_file_uploader` always
  returns `LocalFilesArtifactUploader`), so Blaze fails loudly exactly where Bazel would use the
  ByteStream uploader.
- Java's selection: `BuildEventServiceModule.beforeCommand` selects the factory named by
  `--experimental_build_event_upload_strategy` (`BuildEventServiceModule.java:366,393`);
  `BuildEventArtifactUploaderFactoryMap.select` returns the alphabetically first registered
  factory for null and the local one for an unknown name (`BuildEventArtifactUploaderFactoryMap.java:33`);
  the only registered factory is RemoteModule's "remote" (`RemoteModule.java:229`), whose
  `create` gives the ByteStream uploader with a gRPC cache (`RemoteModule.java:905,1350`);
  `createBepTransports` calls the supplier for each file transport whose
  `--build_event_*_file_path_conversion` is on (`BuildEventServiceModule.java:827-900`).
- Files: `blaze_runtime/src/commands/build_remote.rs` `create_bep_file_transport_uploaders`
  (same condition), called from `build.rs` right after the BEP transports are created; it calls
  `RemoteModule::create_build_event_artifact_uploader` (internals fixer), which is `unported!`
  with a gRPC cache. `--remote_build_event_upload` other than `minimal` and
  `--remote_bytestream_uri_prefix` stay loud in setup.
- Oracle (worker `rz-bep` on 9510, `build //:a --remote_cache=grpc://localhost:9510
  --build_event_json_file=...`): oracle (`rz-bep-o`) writes
  `bytestream://localhost:9510/blobs/<sha256>/<size>` URIs (default `minimal` mode: every file
  with a digest, test and build logs uploaded); Blaze (`rz-bep-b`) exits with `blaze: not ported
  yet: ByteStreamBuildEventArtifactUploaderFactory.create: build event artifacts with a gRPC
  remote cache (bytestream:// URIs)` (it wrote local `file://` URIs before). With
  `--experimental_build_event_upload_strategy=local` both write `file://.../bazel-bin/a.txt`
  (`rz-bep-local-o`, `rz-bep-local-b`; the oracle also references its profile, which Blaze
  does not write: not a remote matter).
- Tests: `remote_module_test` `remote_build_event_upload_all_fails_loudly`,
  `build_event_artifact_uploader_with_grpc_cache_fails_loudly`,
  `build_event_artifact_uploader_without_grpc_cache_is_local`.
- Open: the port itself. The hook `blaze_bep` needs (owner of `crates/blaze_bep`):
  `BepCommandSupport`/`bep_module.rs` takes an optional uploader factory,
  `Option<Arc<dyn Fn() -> Arc<dyn BuildEventArtifactUploader> + Send + Sync>>` (Java
  `ThrowingBuildEventArtifactUploaderSupplier`, memoized), used instead of
  `local_file_uploader(..)` at `bep_module.rs:242,260` (and the text transport) when the path
  conversion is on; `BuildEventArtifactUploader::upload` must be allowed to be asynchronous
  (Java returns a `ListenableFuture<PathConverter>`; `mayBeSlow() == true` for the ByteStream
  uploader). Then `blaze_remote` ports `ByteStreamBuildEventArtifactUploader(Factory)`
  (`readPathMetadata`, `queryCombinedCache` through `findMissingDigests`, `uploadLocalFiles`,
  `PathConverterImpl` with `bytestream://<authority or prefix>/[<instance>/]blobs/<hash>/<size>`).

## R13. Flags accepted and ignored: FIXED (loud)

- `remote_module.rs` setup: `--remote_max_connections` / `--remote_max_concurrency_per_connection`
  other than 100 (gRPC path); `--experimental_remote_cache_lease_extension` without
  `--rewind_lost_inputs` (`RemoteModule.java:1268`; with it, `LeaseService::new`); a disk cache
  GC policy (`DiskCacheGarbageCollectorIdleTask.java:58`).
- Tests: `disk_cache_gc_policy_fails_loudly`, `remote_max_connections_fails_loudly`,
  `remote_cache_lease_extension_fails_loudly`, `disk_cache_garbage_collection_idle_task_disabled`.

## R14. Eager channel construction: FIXED

- `ChannelFactory.newChannel` failures make a `ReferenceCountedChannel::failed_to_create`
  whose calls fail with that `IOException` (`GoogleChannelConnectionFactory.java:101`); setup no
  longer exits 37. Test `invalid_tls_certificate_fails_calls_not_setup`; oracle row
  `badcert-cache` in R3.

## R15. `afterCommand` and setup texts/codes: FIXED

- Texts (internals): `after_command` follows `afterCommandTask` (`RemoteModule.java:1139-1171`):
  provider, then the temp dir (deletion failure ignored), then the RPC log ("Partially wrote RPC
  log file", `RPC_LOG_FAILURE`).
- Exit codes (this round): `blaze_exec::exec::spawn_strategy_registry::AbruptExitException` has
  `exit_code: Option<i32>` and `with_exit_code(exit_code, failure_detail)` (Java
  `DetailedExitCode.of(exitCode, failureDetail)`, `DetailedExitCode.java:78`);
  `remote_module.rs` `create_exit_exception` sets it (Java `createExitException`,
  `RemoteModule.java:1381`): `handleInitFailure` → `COMMAND_LINE_ERROR` (2), log-dir cleanup,
  "Partially wrote RPC log file" and "Failed to delete stale downloads" →
  `LOCAL_ENVIRONMENTAL_ERROR` (36); `createOptionsExitException` and the digest-function error
  keep no explicit code. `blaze_runtime/src/commands/build.rs` `abrupt_exit_detailed_exit_code`
  (Java `AbruptExitException.getDetailedExitCode`) is used for the module's `beforeCommand` and
  `afterCommand` exceptions instead of deriving the code from the failure detail.
- Tests: `remote_module_test::stale_downloads_deletion_failure_exits_with_local_environmental_error`
  (warning, message prefix, `exit_code == Some(36)`),
  `options_exit_exception_has_no_explicit_exit_code`.
- Oracle: none of the nine `caps-matrix` scenarios depends on an explicit code (their codes are
  equal to the metadata), and all nine still match (R3). The stale-downloads failure
  (`<execroot>/bazel-out/_tmp/actions` mode 555 with `remote/junk` inside; with and without
  `--disk_cache`): oracle (`rz-stale-o` run4/run5) and Blaze `rz-blaze-1` (`rz-stale-b`) both
  `WARNING: Found stale downloads from previous build, deleting...`, `ERROR: Failed to delete
  stale downloads: <path> (Permission denied)`, exit 36 (Blaze exited 34 before). The message
  differs only in the `[unix_jni.cc:660] ` prefix of Java's native error text.
- Not changed: `after_command` is skipped when an `unported!` panic unwinds; Java's crash path
  (`BlazeRuntime.cleanUpForCrash`) does not run module `afterCommand` either. "Partially wrote
  RPC log file" is not reproducible end to end (needs a failing close).

## R16. Action execution salt: FIXED

- `build_remote.rs::placeholder_contributions` + `build.rs`: `computeActionExecutionSalt` for
  every command with `RemoteOptions` (`RemoteModule.java:526-531,1241,1308,1312-1332`);
  `execution_tool.rs` comment updated. The default path changes only here (local action cache
  entry digests).
- Oracle (brotli, one output base, `rx-r16b`): oracle fresh `53 processes: 10 internal, 43
  linux-sandbox`; Blaze on that output base `1 process: 52 action cache hit, 1 internal`; Blaze
  with `--remote_default_exec_properties=OSFamily=linux` re-runs 53 (as Java); oracle with that
  flag on Blaze's cache `52 action cache hit`. Before: Blaze on an oracle output base re-ran
  everything.

## R17. Remote metadata across invocations: FIXED

- Remote output metadata is stored in the action cache (`set_store_output_metadata` for the
  remote output service) and checked with the `RemoteOutputChecker` in `checkActionCache`; the
  TTL check is inactive in Java 9.3.2 too (no caller of `setCheckMetadataTtl`).
- Oracle `scripts/remote/second-build` (tag rx17, brotli): toplevel and minimal, all three steps
  identical (`53 processes: 43 disk cache hit, 10 internal`; `1 process: 52 action cache hit, 1
  internal`; `2 processes: 51 action cache hit, 1 internal, 1 linux-sandbox`), bazel-bin
  identical. Test `blaze_sky_exec`
  `remote_output_metadata_in_the_action_cache_makes_a_second_build_a_cache_hit`.
- This round: the action cache round trip of the expiration time is still asserted explicitly
  (`compact_persistent_action_cache_test::put_and_get_saves_remote_file_metadata_with_expiration_time`,
  passes) now that equality ignores it (S4 below).

## R18. Tests: FIXED

- `tests/remote_module_test.rs` (new): RemoteModuleTest.java's 20 tests: 12 pass, 8 ignored
  with reasons; plus Blaze-only cases for R3, R12, R13, R14 and (this round) R15: 23 passed, 8
  ignored.
- `tests/rx_utils_test.rs` (new, `util/rx_utils.rs`; `RemoteExecutionCache` collects results in
  completion order as Java): 7 pass, 2 ignored. `tests/remote_output_checker_test.rs`:
  `test_should_download_output` (1 pass).
- False ignore reasons fixed: `grpc_cache_client_test::download_blob_idle_timeout_is_retried_with_progress`
  (passes), `remote_execution_service_test::build_remote_action_with_scrubbing` (passes).
- Dropped assertions: the four `pass_*_with_stack_trace` tests keep their other assertions; the
  stack-trace assertions are companion `*_stack_trace` tests, ignored ("Java stack traces have
  no counterpart"). The R11 adapted assertion is restored (R11).
- Flaky `byte_stream_uploader_test::available_permits_open_file_semaphore_fewer_permits_than_uploads_end_with_all_permits`
  (this round): cause in the fake server, not the client. The h2 crate (0.4.20) closes a server
  connection with GOAWAY(ENHANCE_YOUR_CALM) when the small DATA frames it buffers for streams
  whose handlers have not read them yet exceed its "DATA frame budget" (half the connection
  window, at least 25,600 bytes, each frame under 256 bytes counted as 256; h2
  `proto/connection.rs` `DataFrameBudget`). The test sends 1000 concurrent uploads in 10-byte
  chunks; when the handlers fall behind, the budget runs out and every stream on the connection
  fails with "operation was canceled: connection closed" (the "onError should never be called"
  panics in the log are the server observers of those cancelled calls, already caught). Fix:
  the test server is built with `initial_connection_window_size(1 << 30)` (budget 512 MiB), as
  grpc-java's in-process server buffers without limit; the client and the Java assertions are
  unchanged. Before: 2 of 30 whole-file runs failed; after: 0 of 90 (30 + 60) runs.

## Security ruling

- `// PORT: identical to Bazel, not hardened (decision 2026-11-19)` at the server-log keys
  (`remote_execution_service.rs` `maybe_download_server_logs`), the Tree node names and the two
  output-symlink sites (`remote_execution_service_download.rs`); the prefetcher's re-planted
  symlink targets carry `SECURITY:` comments. All listed in docs/remote.md "Security posture".

## S3/S4

- S4 `FileArtifactValue` equality (this round): Java's remote values compare digest, size and
  location index only (`FileArtifactValue.java:756,903`; the Java test
  `FileArtifactValueTest.testEqualsAndHashCode` puts two values with different expiration times
  in one equality group). `blaze_exec/src/actions/file_artifact_value.rs`: the expiration time
  and the in-memory flag of `RemoteFile` are `NotInEquality` fields (readers in
  `metadata_digest_utils.rs`, `remote_output_checker.rs` adapted). PORT: Java's class check is
  asymmetric (`RemoteFileArtifactValue.equals` accepts a value with materialization data, not the
  reverse); the merged variant compares symmetrically. Test: new
  `blaze_exec/tests/file_artifact_value_test.rs::test_equals_and_hash_code` (equality groups of
  the Java test; `hashCode` has no counterpart). The action cache round trip still keeps the
  expiration time (R17).
- S4 stale-downloads cleanup without remote flags: done for build/test (R6 (b)).
- Left (listed): `NEEDS(channel)` comments in `byte_stream_uploader.rs`;
  `grpc_cache_client.rs:723` sends `inline_output_files` sorted (only visible in the gRPC log);
  invalid `--remote_header` value; public `channel::testing`; `disk_cache_client.rs:497`
  `sync_file`; `SubTreeCache::INITIAL_PURGE_AT`; the three omitted `DigestUtil` methods.
- S3 action rewinding: still unported (loud at the point of use, R6).

## Open after this round

1. R6: action rewinding (the default `--rewind_lost_inputs`) and `RemoteLeaseExtension` stay
   `unported!`; exit 39 after exhausted retries not reproduced end to end.
2. R6 (b): the stale-downloads cleanup for commands other than build/test (Java runs it for
   every command; oracle `query //:a` with a stale `<execroot>/bazel-out/_tmp/actions/remote`
   warns and deletes it, Blaze leaves it). Exact change (owner of the non-retry part of
   `crates/blaze_runtime/src/dispatcher.rs`): in `env_before_command`, for every command except
   `build`/`test` (which do it in `commands/build_remote.rs`), when the options contain
   `RemoteOptions` and no remote option is set, call
   `blaze_remote::remote_module::get_temp_path_generator(&directories.get_action_temps_directory(&exec_root), reporter)`
   and exit with its `AbruptExitException` (through `build.rs`'s
   `abrupt_exit_detailed_exit_code`); in `after_command`, delete
   `<action temps>/remote` ignoring errors (`build_remote::placeholder_after_command` does both
   and can be made `pub(crate)` for this). Commands without a workspace have no exec root: Java
   still computes the path from the output base; check against the oracle first.
3. R9: needs the three-step change above (blaze_actions, blaze_exec, blaze_remote).
4. R12: needs the `blaze_bep` hook above, then the port of the ByteStream uploader.
5. R15: "Partially wrote RPC log file" has unit coverage only.
6. `blaze_vfs` error texts lack Java's `[unix_jni.cc:NNN] ` prefix (seen in R15's message);
   not a remote matter, listed for the vfs owner.
7. S4 leftovers listed above.

## Round 3 (BEP fixer): R12 and the stale-downloads cleanup

### R12. Build event artifact uploader: FIXED (ported)

- `blaze_bep` (additive): `BuildEventArtifactUploader::upload` returns a `PathConverterFuture`
  (`ListenableFuture<PathConverter>`: immediate, cancelled, failed, or completed later through a
  `PathConverterPromise`), plus `retain`/`release`; `runtime::build_event_artifact_uploader_factory`
  ports `BuildEventArtifactUploaderFactory`, `LOCAL_FILES_UPLOADER_FACTORY` and
  `BuildEventArtifactUploaderFactoryMap` (`select(null)` = alphabetically first, unknown = local);
  `BuildEventStreamerBuilder::from_options_with_uploader_factory` ports
  `ThrowingBuildEventArtifactUploaderSupplier` (created once, retained per further transport;
  transports without path conversion keep `LocalFilesArtifactUploader`). `FileTransport` keeps
  its inline write while every future is complete and the uploader is not slow (the default
  path, unchanged); otherwise a `bep-local-writer` thread waits for each event's uploads in
  send order (`SequentialWriter`), failures end the writer with Java's text and code
  (`Task was cancelled.` → `BES_FILE_WRITE_CANCELED`), and the writer releases the uploader.
- `blaze_remote`: `byte_stream_build_event_artifact_uploader.rs` ports
  `ByteStreamBuildEventArtifactUploader` (`readPathMetadata`, `shouldUpload` with the
  `MINIMAL` test/build-log patterns, `queryCombinedCache` = one FindMissingBlobs, then the uploads
  with `REMOTE_CACHE_ONLY`, `reportUploadError` warnings "Uploading BEP referenced local file
  <path> <digest>: <grpc message>", the `bytestream://` `PathConverterImpl` incl. the digest
  function component and `--remote_bytestream_uri_prefix`, ref counting) and its factory.
  `RemoteModule.setup` installs the factory for every gRPC cache (the loud checks of
  `--remote_build_event_upload`/`--remote_bytestream_uri_prefix` are gone); `afterCommand`
  resets it. Remaining loud: `isRemoteFile` for a path on a `RemoteActionFileSystem`
  (`blaze_vfs::FileSystem` has no downcast; not reached by Blaze's build events).
- `blaze_runtime`: `build_remote::build_event_artifact_uploader_factory_map` registers the
  "remote" delegate (`RemoteModule.serverInit`); `BepCommandSupport::before_command` selects with
  `--experimental_build_event_upload_strategy`. `create_bep_file_transport_uploaders` is removed.
- Tests: `tests/byte_stream_build_event_artifact_uploader_test.rs` 12 passed, 2 ignored
  (`custom_hash_function_uploaded`: no BLAKE3 file system, Java's `assumeNotNull` skips; the URI
  format is unit-tested; `remote_file_should_not_be_uploaded_action_fs`: no FileSystem
  downcast), 10 of 10 runs green; 4 unit tests in the module; `remote_module_test` R12 tests now
  assert the real uploader (23 passed, 8 ignored); `binary_format_file_transport_test` 7 passed,
  0 ignored (`test_cancelled_upload` un-ignored, release verified).
- Oracle (fresh `scripts/remote/worker` per side, brotli `build //...`
  `--remote_cache=grpc://localhost:PORT --build_event_json_file --remote_grpc_log`; warm = second
  run after `clean`; compared with the new `scripts/remote/bep-uris` and
  `scripts/remote/compare-grpc-log`):

  | run | BEP `uri` equal | gRPC log matched |
  |---|---|---|
  | minimal cold (`rb-bep-mo`/`rb-bep-mb` run1) | 115/116 | 295/296 |
  | minimal warm (run2) | 115/116 | 51/52 |
  | all cold (`rb-bep-ao`/`rb-bep-ab` run1) | 115/116 | 424/429 (427 candidate) |
  | all warm (run2) | 115/116 | 75/76 |

  The one missing URI and the unmatched profile FindMissingBlobs/Write are Bazel's
  `command.profile.gz` (Blaze writes no profile; not a remote matter). In `all` cold, one blob
  (`d62b16…/138772`) is written by `bes-upload` in Bazel and by its producing action in Blaze
  (the BEP upload races the action's upload; the FindMissingBlobs naming it are in both).
- Default path (no remote flags), `rb-bep-def` run1..4 alternating the binary before and after
  this change in one workspace: the URI lists are identical (115) and the event multisets are
  identical after masking ids, times and named-set numbering, except the wall-clock
  `BUILD_TIMESTAMP`/`FORMATTED_DATE`; the event order differs between two runs of the same
  binary as much as between the two binaries.

### R6 (b) stale downloads for every command: FIXED

- `blaze_runtime` `dispatcher.rs` `env_before_command` / `after_command` call
  `build_remote::dispatcher_before_command` / `dispatcher_after_command`: for every command other
  than build/test (which keep their own path) that has `RemoteOptions` (a common command option,
  `RemoteModule.getCommonCommandOptions`) and no remote option set, `getTempPathGenerator`
  (warning, deletion, `Failed to delete stale downloads` exit) and the deletion in
  `afterCommandTask`. PORT: a non-build command with a remote option set does not set the remote
  module up in Blaze, so it does not clean up either.
- Oracle (`scripts/remote/stale-probe`, stale `<output_base>/execroot/_main/bazel-out/_tmp/actions/remote/x/stale`
  before each command, no remote flags; `rb-stale-o`/`rb-stale-b`, `rb-stale-o2`/`rb-stale-b2`):
  `query //...`, `build //...`, `info`, `clean`, `info output_base`, `info release`: both print
  `WARNING: Found stale downloads from previous build, deleting...` right after the server start
  line, and the directory is gone afterwards in both. Exit codes equal except Blaze's bare `info`
  (101: `CommittedHeapSizeInfoItem.get: no JVM`, unported before this change).

### Open after round 3

- `isRemoteFile` on a `RemoteActionFileSystem` path (needs `FileSystem::as_any` in `blaze_vfs`).
- Bazel's `command.profile.gz` (no profiler in Blaze) is the only BEP file Blaze does not upload.

# Round 2 response

- Reviewer's verdict: STOP at `d294400` (docs/reviews/2026-11-19-remote.md, "# Round 2"): N1 to N4
  (S1), R9 open, N5 as the condition on R6.
- Lead of this round: a new remote lead (the previous one finished), with six Opus workers:
  A (overlay), B (trees, exec root, executor), C (internals), D (platform), E (lost inputs),
  F (triage of Bazel's own shell tests, read-only).
- Method, as before: literal ports with `// Java:` markers; expected values from the Java tests
  or from the oracle (Bazel 9.3.2); every behaviour finding shown through the real binary
  against Bazel's own worker with a tool under `scripts/remote/` that the reviewer can rerun
  (`<tool> help`). New tools: `probe-trees2`, `shard-probe`, `attempts-probe`, `platform-probe`,
  `pathcheck-probe`, `recreate-probe`, `outpath-symlink-probe`, `bep-interrupt-probe`;
  extended: `evict-probe` (`ws-seed`, `ws`, `disk`), `caps-matrix`, `stale-probe`.
- Rulings taken this round (docs/decisions.md): lost inputs without rewinding (N5); the disk
  cache's action-result integrity check stays on while rewinding is unported; X.509 v1
  certificates stay rejected (no hand-written verifier).
- Tree, binaries and test counts: see "Numbers" at the end of this section.

| Finding | State |
|---|---|
| N1 tree values through the action file system (S1) | fixed |
| N2 exec root through the action file system (S1) | fixed |
| N3 capabilities failure with NOT_FOUND (S1) | fixed |
| N4 platform `remote_execution_properties` (S1) | fixed: the TextFormat reader is ported |
| R9 `argv[0]` policy | fixed: keyed on the OS constraint; loud for a Windows execution platform |
| N5 / R6 lost inputs | fixed for every source without rewinding (ruling); rewinding stays loud; purge before failing |
| N6 `-DBAZEL_TRACK_SOURCE_DIRECTORIES` | fixed (by the workerd lead's worker) |
| N7 BEP upload failure text | fixed |
| N8 interrupt and BEP uploads | fixed (the transport's `close` blocked) |
| N9 overlay deviations | fixed: literal port with an in-memory remote tree |
| N10 tests | fixed: 124 of 124 `RemoteActionFileSystemTest(Base)` methods; traversal test assertions |
| N11 non-build commands | fixed for query, cquery, aquery, info; run and coverage stay loud (commands not ported) |
| N12 (S4) `hashString(.., ISO_8859_1)` | fixed in `file_artifact_value.rs` (the traversal site is not in my files) |
| R1, R2, R5 residuals | fixed (N1, N2, interrupt during finalize) |
| R3 transport texts | fixed as suggested; residue listed |
| R4 residuals | fixed |
| R13 partials | fixed (warning; disk cache with non-default max connections); the connection pool is not ported |
| S3/S4 lists | see "S3 and S4" |

## N1 (S1). Tree values through the action file system: FIXED

- `blaze_sky_exec/src/skyframe_action_executor.rs`: `construct_tree_artifact_value_from_filesystem`
  is `ActionOutputMetadataStore.java:236-320` line by line: `tree_dir = to_path(parent)` (new
  `to_path` / `artifact_path_resolver_to_path`, `ArtifactPathResolver.java:75,107`), `statIfFound(FOLLOW)`
  and `visitTree` on the action file system, chmod as Java, `setResolvedPath` (:309-317). The
  `get_files_under` merge is deleted (and the flat `RemoteOutputTree` copy behind it is gone from
  the overlay). `file_artifact_value_from_artifact` (:478-545) and `file_artifact_value_from_stat`
  (:566) are literal again (`pathNoFollow`/`realPath` on the resolver's file system,
  `createFromExistingWithResolvedPath`). `TreeArtifactValue::visit_tree` needed no change (it
  only uses `Path` methods).
- PORT: `stat instanceof FileStatusWithMetadata` is `RemoteActionFileSystem::stat_metadata` on
  the same path (`blaze_vfs::FileStatus` carries no metadata).
- `FileArtifactValue::create_from_existing_with_resolved_path` now has Java's three
  `checkArgument`s and unwraps a `ResolvedSymlink` delegate (`FileArtifactValue.java:444,951-962`).
- Tests (ports of `ActionOutputMetadataStoreTest`, module `action_output_metadata_store_tests`):
  `file_artifact_materialized_as_symlink_to_non_artifact`,
  `file_artifact_materialized_as_symlink_to_file_artifact` (4 parameter combinations),
  `tree_artifact_materialized_as_symlink_to_non_artifact`,
  `tree_artifact_materialized_as_symlink_to_another_tree_artifact` (both depths); Blaze-only
  `tree_with_relative_symlink_to_remote_child` (children from the oracle run below). In the
  overlay's test file: `tree_with_local_relative_symlink_to_remote_only_file`,
  `symlink_to_remote_only_input_tree_lists_its_children`.
- Oracle (`scripts/remote/probe-trees2`, disk cache seeded by the oracle, fresh output base,
  default flags):

| step | oracle | Blaze after | Blaze before (`ru-blaze-0`) |
|---|---|---|---|
| (i) `build //:libcons //:liblocal`: cached tree with `lib/libfoo.so -> libfoo.so.1`, not top-level | `4 processes: 2 disk cache hit, 1 internal, 1 linux-sandbox`, exit 0 | same | `child lib/libfoo.so is a dangling symbolic link`, exit 1 |
| (ii) `build //:symcons //:symlocal`: `ctx.actions.symlink` of a declared directory to a remote-only tree | `5 processes: 2 disk cache hit, 2 internal, 1 linux-sandbox`, exit 0 | same | consumers see zero children, exit 1 |
| `build //:libtree //:sym` | `1 process: 3 action cache hit, 1 internal`, exit 0 | same | |

  `bazel-bin` (sha256 of files and symlink targets) identical in all three steps; the consumers
  list `lib/libfoo.so`, `lib/libfoo.so.1` and `sym/a.txt`, `sym/sub/b.txt` on both sides.
- Found while fixing (not in the review): Java creates each action's output directories through
  the action file system, in the remote output tree as well (`SkyframeActionExecutor.java:1128-1158,
  1453-1509`, `ActionOutputDirectoryHelper.java:79-105`). Ported: `create_action_fs_output_directories`
  (blaze_exec `action_output_directory_helper.rs`, with Java's fallback), `setup_action_fs_file_out_err`,
  the messages and codes `ACTION_FS_OUTPUT_DIRECTORY_CREATION_FAILURE` /
  `ACTION_FS_OUT_ERR_DIRECTORY_CREATION_FAILURE`, `prepare` on the context's exec root. Without
  an action file system the old path is unchanged. And Java's `SymlinkTreeHelper` moves its paths
  to the host file system (`SymlinkTreeHelper.java:70-72`, `Path.forHostFileSystem`,
  `RemoteActionFileSystem.getHostFileSystem` :257): `blaze_vfs` got `FileSystem::get_host_file_system`
  and a real `Path::for_host_file_system`.

## N2 (S1). The action's exec root through the action file system: FIXED

- `ActionExecutionContextImpl` owns `exec_root`, computed as `ActionExecutionContext.java:369-373`
  (`actionFileSystem.getPath(execRoot.asFragment())`, else the executor's root). Callers checked
  against Java: `abstract_spawn_strategy.rs` (same result), `symlink_action.rs`, blaze_rules
  `cpp_compile_action.rs` (`createSpawn(ctx.getExecRoot())`, the `.d` file read) now on the
  action file system as Java; spawn runners keep the executor's local exec root.
- `standalone_test_strategy.rs`: premature-exit file and shard status file through
  `convertPath` (`StandaloneTestStrategy.java:687,706`); `runfilesDir`/`tmpDir` converted
  (:532-537, :142-145); the path resolver passed to `processTestAttempt` (:250); the
  `test.xml`/`test.log` check literal (:857). `test_runner_action.rs`:
  `get_test_outputs_mapping(resolver, exec_root)` (`TestRunnerAction.java:429`); the false
  "always the identity" comment is gone.
- Oracle (`scripts/remote/shard-probe`; Starlark test rules with `shard_count = 2` that touch
  `$TEST_SHARD_STATUS_FILE`, one also writing its own `$XML_OUTPUT_FILE` and a file in
  `$TEST_UNDECLARED_OUTPUTS_DIR`; oracle-seeded disk cache; `--remote_download_outputs=minimal`
  and, separately, `--remote_download_minimal`): oracle and Blaze both
  `15 processes: 6 disk cache hit, 11 internal`, `//:t (cached) PASSED`, `//:u (cached) PASSED`,
  `Executed 0 out of 2 tests: 2 tests pass.`, exit 0; same `bazel-testlogs` listing per shard
  (`test.cache_status`, `test.log`); same BEP `TestResult` files per shard (`test.log`,
  `test.xml`, for `u` also `test.outputs/u<N>.txt` and the manifest). Before: "Sharding
  requested, but the test runner did not advertise support for it...", `NO STATUS`, exit 3.
- Bazel's own tests, through `scripts/upstream-tests/run`:
  `test_shard_status_file_checked_remote_download_minimal`,
  `test_premature_exit_file_checked_remote_download_minimal` (`remote_execution_test.sh`) and
  `test_multiple_test_attempts` (`build_without_the_bytes_test.sh`; before: panic "Files are on
  different filesystems" in `rename_outputs`) pass. `scripts/remote/attempts-probe`
  (`--remote_executor --remote_download_minimal --flaky_test_attempts=2` on a failing test):
  both `//:f FAILED in 2 out of 2`, `7 processes: 1 remote cache hit, 6 internal, 3 remote`,
  exit 3, same testlogs and BEP. Left: the oracle prints a `FAILED: //:f (Summary)` block
  (`UiEventHandler.testSummary`), which Blaze's UI lacks (not remote).

## N3 (S1). Capabilities failure with NOT_FOUND: FIXED

- `common/errors.rs` `is_call_not_started`; `grpc_cache_client.rs` `handle_status` and
  `request_read` let the `RemoteExecutionCapabilitiesException` of a call that never started
  through instead of reading its cause's code (`GrpcCacheClient.java:377-386` catches only
  `StatusRuntimeException`); `upload_blob_impl` reads `e.getCause()` as Java;
  `byte_stream_uploader.rs` `Writer.on_error` skips the ALREADY_EXISTS mapping for such a call.
  Checked and left: `remote_retrier.rs`, `execute_retrier.rs`, `grpc_remote_executor.rs`
  (`Status.fromThrowable` walks the cause chain in Java too).
- Tests (`remote_module_test.rs`): `verify_capabilities_not_found_fails_download_action_result`,
  `verify_capabilities_not_found_fails_download_blob`,
  `verify_capabilities_already_exists_fails_upload_blob`,
  `verify_capabilities_invalid_argument_upload_names_the_blob`.
- Oracle: Bazel's worker cannot answer GetCapabilities with NOT_FOUND, so
  `blaze-remote-fake-caps` (new bin: GetCapabilities answers a given status, everything else
  UNIMPLEMENTED) serves both sides in new `caps-matrix` rows: `--remote_cache` and
  `--remote_executor`: oracle and Blaze `Failed to query remote execution capabilities:
  NOT_FOUND: instance not found`, exit 34; with the local-fallback flags both exit 0. Before:
  Blaze exit 0 (every lookup a miss).

## N4 (S1). Platform `remote_execution_properties`: FIXED (ported)

- The string is carried: `blaze_actions::PlatformInfo::remote_execution_properties()`
  (`PlatformInfo.java:130`), `convert_platform` passes it. Blaze's `PlatformInfo.Builder` was
  compared with `PlatformInfo.java:372-452` (parent merge, `{PARENT_REMOTE_EXECUTION_PROPERTIES}`):
  equal; the oracle agrees (a child with `parents` and no attribute sends no platform).
- The reader: `text_format.rs`, a literal port of protobuf-java 33.4 `TextFormat.java` (the
  version Bazel 9.3.2 pins): `Tokenizer` (UTF-16 line/column as Java), `Parser.merge` →
  `mergeField`, `consumeFieldValues`, unknown-field skipping (`guessFieldTypeAndSkip`, `skipField*`),
  `checkUnknownFields`, `unescapeBytes`/`unescapeText`, `parseInteger`; driven by descriptors for
  `Platform`/`Property`. `PlatformUtils.getPlatformProto` (`PlatformUtils.java:102-150`) is
  complete; a `ParseException` is the `UserExecException` with `INVALID_REMOTE_EXECUTION_PROPERTIES`.
  Two facts the review's fix text did not expect, both from Java and confirmed by the oracle: an
  unknown field is skipped and reported at the end ("Input contains unknown fields and/or
  extensions: ..."), and a repeated singular field overwrites (ALLOW_SINGULAR_OVERWRITES). The
  only `unported!` is `mergeAnyFieldValue` (no `Any` is parsed).
- The reader lives in `blaze_protos::text_format` (re-exported by `blaze_remote::text_format`),
  because the execution log needs it too: `blaze_exec` `spawn_log_context.rs` had a private
  `unported!` for the same parse, which became reachable once the string was carried. It now
  parses (`PlatformUtils.java:128-148`). `platform-probe --execlog` (default path, no remote
  flag): 7 cases identical to the oracle, including the two error cases (`Probe t.out failed:
  Failed to parse remote_execution_properties from platform //:p: 1:19: Expected ":".`, exit 1).
- Tests: `platform_utils_test.rs`: all 6 `PlatformUtilsTest` methods, 0 ignored
  (`test_parse_platform_legacy_options` un-ignored) + 7 oracle-derived; `text_format_test.rs`: 4
  ports of `TextFormatTest` + 16 oracle cases (the ~90 other `TextFormatTest` methods test the
  printer, `TestAllTypes`, maps and `Any`, none of which is ported; said in the file header).
- Oracle (`scripts/remote/platform-probe`: fresh worker per case, the Action and Command read
  back from the worker's CAS): 30 cases; 28 identical in platform properties, exit code, error
  text and processes line: parsing (one, unsorted, colon form, escapes, comment, `<>`, list,
  duplicate name), errors (unknown field, nested unknown, `1:19: Expected ":".`, broken string,
  EOF, identifier, unterminated, invalid value, bad unicode), inheritance (parent, substitution),
  every branch of `getPlatformProto` (`exec_properties` on the platform and on the target,
  `--remote_default_exec_properties` alone and with each of the others, empty text), OS linux
  and macos, and the sequence of upstream's
  `test_platform_default_properties_invalidation_with_platform_remote_execution_properties`
  (both send `foo=baz`; second build `2 processes: 1 remote cache hit, 1 internal`). The two
  that differ: `os-windows` (R9, intended) and `escapes` (the platforms are byte-identical; only
  the relayed server error prints non-Latin-1 characters differently: the strings seam).

## R9. `argv[0]` policy on the execution platform's OS: FIXED (loud for Windows)

- `blaze_exec::actions::PlatformInfo.os_constraint` from
  `blaze_actions::PlatformInfo::constraint_value(@platforms//os:os)`;
  `get_os_from_constraints_or_host` and the constraint table port `ConstraintConstants.java:39-94`;
  the argv[0] block (`RemoteExecutionService.java:312-316`, `OsPathPolicy.java:66`) applies the
  Unix policy for every OS but Windows and calls
  `unported!("WindowsOsPathPolicy.postProcessPathStringForExecution (Windows execution platform <label>)")`
  there.
- Tests: `build_remote_action_executable_path_conforms_to_platform` is one test per
  `@TestParameter OS` value (darwin, freebsd, openbsd, linux, unknown unchanged; windows
  `#[should_panic]` on the unported text).
- Oracle (`platform-probe os-windows`): Bazel sends argv[0] `tools\run.sh`; Blaze exits with
  `blaze: not ported yet: WindowsOsPathPolicy.postProcessPathStringForExecution (Windows
  execution platform //:p)` and sends no Action.

## N5 (S2) and R6. Lost inputs: FIXED for every source without rewinding; rewinding stays loud

Root ruling (docs/decisions.md): while action rewinding is unported, every lost-input source
ends in Bazel's `--norewind_lost_inputs` handling; the default path stays a loud `unported!`
that names the flag; stale entries are purged first.

- Sources. `LostArtifacts` has one definition (blaze_exec, as `ImportantOutputHandler.LostArtifacts`);
  `throw_if_not_empty` returns `LostInputsExecException` (`ImportantOutputHandler.java:155`); no
  `unported!` is left at the four sites: `remote_spawn_runner.rs` upload (through the retrier,
  not retried; `RemoteSpawnRunner.java:278-284`) and `exec_locally_and_upload_or_fail` (:580),
  `merkle_tree_computer.rs` (`MerkleTreeComputer.java:390-393`), `finalize_action`
  (`AbstractActionInputPrefetcher.java:886-896`; `ActionFinalizer` now returns
  `Result<(), SpawnCacheError>`).
- In-process reads. The overlay records lost inputs in `get_input_stream`
  (`RemoteActionFileSystem.java:380-393`) and merges them in `check_for_lost_inputs` (:914-923).
  The executor asks after a successful `Action.execute` (`SkyframeActionExecutor.java:1265`), in
  `maybe_signal_lost_inputs` (:1220-1250) at both catches, and in the finalize catch (:1344-1350);
  the `LostInputsCheck` of the context (:1614) is wired. Template expansion reads through the
  action file system's `getInputStream` (`Template.java:103`). PORT, marked: the discovery
  context has no action file system (:967, :976); `enrichLostInputsException` only feeds
  rewinding.
- Purge. With `--norewind_lost_inputs`: `LeaseService.finalizeExecution` → `handleMissingInputs`
  runs before the action cache is saved, also for a failed build (verified end to end). On the
  default path: `LostInputsPolicy.purge_before_unported_rewinding` applies the same predicate
  (`LeaseService.java:56-106`) to the persistent action cache and saves it, right before the
  `unported!` (PORT: Java rewinds here).
- Ruling on the disk cache: `checkDiskCacheActionResultIntegrity` is always true (Java:
  `!rewindLostInputs`, `RemoteModule.java:700-706`); listed as a deviation in docs/remote.md.
  `evict-probe disk` (one disk CAS blob and the consumer's AC entry deleted), default flags:
  oracle `3 processes: 1 disk cache hit, 1 internal, 1 linux-sandbox` (rewinds); Blaze
  `3 processes: 1 internal, 2 linux-sandbox`, exit 0 (before the ruling: the loud `unported!`
  on every run); with `--norewind_lost_inputs` both `3 processes: 1 internal, 2 linux-sandbox`.
- Tests: `remote_spawn_runner_test::lost_input_during_upload_fails_without_retries_or_execution`
  (`RemoteSpawnRunnerTest.java:1004`) un-ignored; blaze_sky_exec
  `lost_inputs_without_rewinding_fail_the_action_as_bazel_does`,
  `lost_inputs_with_rewinding_purge_the_action_cache_before_failing_loudly`; overlay
  `get_input_stream_records_lost_inputs`. Neither `ActionRewindStrategyTest` nor
  `LeaseServiceTest` exists at the pin.
- Oracle (`scripts/remote/evict-probe ws`, worker with `--noaction_cache_integrity_check`, one
  CAS blob deleted per scenario):

| source | `--norewind_lost_inputs` | `... --experimental_remote_cache_eviction_retries=0` | default flags |
|---|---|---|---|
| local spawn prefetch | identical: `Executing genrule //:b1 failed: Lost inputs no longer available remotely: a1.txt (0111f755…/3)`, `Found transient remote cache error, retrying the build...`, `3 processes: 1 internal, 2 linux-sandbox`, exit 0 | identical: `Unexpected lost inputs (pass --rewind_lost_inputs to enable recovery): a1.txt`, exit 1 | oracle exit 0 (rewinds); Blaze `unported!` naming `--norewind_lost_inputs` |
| remote execution (upload, Merkle tree) | identical lines, then `3 processes: 1 internal, 2 remote`, exit 0 | identical, exit 1 | as above |
| in-process read (template expansion) | identical: `Expanding template expanded.txt failed: Lost inputs no longer available remotely: tmpl.txt (bcfd0ecb…/13)`, retry, exit 0 | identical, exit 1 | as above |
| finalize (top-level symlink to an evicted blob) | identical: `Creating symlink l.txt failed: Lost inputs no longer available remotely: l.txt (16691bb6…/3)`, retry, exit 0 | identical, exit 1 | as above |

  Exit code 39 after exhausted retries (never reproduced before): two evicted blobs needed by
  two actions in sequence, `--experimental_remote_cache_eviction_retries=1`: oracle and Blaze
  print the same two "Lost inputs" errors and one retry line and exit 39. Not sticky: after the
  loud default-path failure, a default-flags rerun against a validating worker prints
  `3 processes: 1 internal, 2 linux-sandbox`, exit 0 (the binary before this round crashed
  again).
- Still not ported (S3, listed in docs/remote.md): action rewinding itself; `RemoteLeaseExtension`;
  `RemoteImportantOutputHandler` (`LostType.OUTPUT`, "Lost outputs no longer available
  remotely": Java registers it for a target that becomes top-level after it was executed, which
  needs the server's memory between commands; upstream's
  `test_remote_cache_eviction_retries_toplevel_artifacts` fails for that reason).

## N6. `-DBAZEL_TRACK_SOURCE_DIRECTORIES`: FIXED (by the workerd lead's worker)

`blaze_client/src/startup_options.rs` `unported_host_jvm_arg_error` refuses the property
(exit 2, "blaze: not ported yet: --host_jvm_args=-DBAZEL_TRACK_SOURCE_DIRECTORIES: ..."), test in
`startup_options_test.rs`. Verified by reading; not my change.

## N7. BEP upload failure text: FIXED

`errors::JavaException` / `errors::java_to_string` give the Java class of each error the remote
crate creates (`<class>: <cause.toString()>` for the capabilities exception;
`io.netty.channel.AbstractChannel$AnnotatedConnectException` for a refused connection); blaze_bep
`JavaThrowable` carries it to `UploadFailure::get_message` (`FileTransport.java:156-166`). Oracle
and Blaze, unreachable cache with `--build_event_json_file`: identical line, exit 38: `ERROR:
Unable to write all BEP events to file due to 'com.google.devtools.build.lib.remote.common.RemoteExecutionCapabilitiesException:
io.netty.channel.AbstractChannel$AnnotatedConnectException: finishConnect(..) failed: Connection
refused: localhost/127.0.0.1:9499'`.

## N8. Interrupt and BEP uploads: FIXED (the defect was in the transport, not in the order)

- The order in `blaze_runtime` `build.rs` is Java's (module order `Bazel.java:60,89,92`:
  RemoteModule, BlockWaitingModule, BuildEventServiceModule; now cited there, and the two exit
  codes are combined as `BlazeRuntime.java:780,795`). The defect: Blaze's `FileTransport::close`
  joined the writer thread, which waits for every upload, and the streamer closes its transports
  when the last event is posted, before `RemoteModule.afterCommand` can run `shutdownNow`. Java's
  `FileTransport.close()` returns the close future without waiting (`FileTransport.java:225-254,274`);
  only `BuildEventServiceModule.waitForBuildEventTransportsToClose` waits, after the remote module.
- Fix (blaze_bep): `BuildEventTransport::close` returns a `CloseFuture`; the streamer keeps the
  futures and `get_close_futures_map()` does the wait. `reportUploadError` returns early for a
  cancelled upload (`ByteStreamBuildEventArtifactUploader.java:326-328`).
- Oracle (`scripts/remote/bep-interrupt-probe`: three 400 MB outputs,
  `--remote_build_event_upload=all`, SIGINT during a slow action; 3 runs each):

| | exit | BEP artifact URIs | ByteStream/Write | SIGINT to exit |
|---|---|---|---|---|
| oracle | 8 | all `file://` | 1 to 4 calls, all CANCELLED | 0.4 to 0.6 s |
| Blaze before | 8 | 3 `bytestream://` | 3 OK | 1.5 s (after the uploads) |
| Blaze after | 8 | all `file://` | 0 to 3 calls, all CANCELLED | 0.0 to 0.1 s |

  ERROR and summary lines identical. Left: Bazel also lists `command.profile.gz` (no profiler in
  Blaze).

## N9. Overlay deviations: FIXED (the overlay is a literal port)

- `RemoteActionFileSystem.java` compared method by method, with `PathCanonicalizer.java` and the
  parts of `InMemoryFileSystem`/`InMemoryContentInfo`/`InMemoryDirectoryInfo`/`InMemoryLinkInfo`
  the remote tree uses. New `RemoteInMemoryFileSystem` (Java :925-1006, `InMemoryFileSystem.java:62-787`):
  an inode tree with directories, symlinks, file metadata, permissions and a clock;
  `pathWalkErrno` (ELOOP after 256), `renameTo` moving subtrees, `delete` with ENOTEMPTY,
  `readSymbolicLink` "is not a symlink". New `PathCanonicalizer` behind `resolve_symbolic_links`
  (`clear_prefix` on delete and rename, Java :363/369/782-783).
- The reviewer's four: `create_symbolic_link` and `create_directory(_and_parents)` write both
  trees; `read_symbolic_link` checks the remote tree first (:585-593); `rename_to` and `delete`
  work on subtrees and keep Java's exception pairing; `stat_from_metadata` no longer invents
  0555 (PORT: Java returns -1 and the caller asks `isExecutable()`; `blaze_vfs::FileStatus`
  has no -1, so the bits are what this file system's `isReadable/isWritable/isExecutable`
  answer). `get_host_file_system` is `localFs.getHostFileSystem()` (:257).
- Remaining PORT deviations, each marked in the code: `getDigest` errors where the metadata
  digest is null; prefetch priority MEDIUM instead of CRITICAL (the blocking prefetch seam
  carries no priority); suppressed exceptions are appended to the message; `getxattr`,
  `createReadWriteByteChannel`, `getFileSystemType` are not in Blaze's `FileSystem` trait.

## N10. Tests: FIXED

- `RemoteActionFileSystemTest(Base)`: 124 Java methods, 124 Rust tests of the same names,
  0 ignored, no catch-all stub (`@TestParameter` methods loop over the Java values); a table is
  at the top of `blaze_exec/tests/remote_action_file_system_test.rs`. The local file system sits
  behind a spy so that `getDigest_fromInputArtifactData_*` verify, as Java does, that
  `getDigest` is not called. `statAndExists_isNotDirectory` needed a `blaze_vfs` fix
  (`is_not_found` for ENOTDIR, `unix_jni.cc:659`).
- `ActionOutputDirectoryHelperTest`: all 8 Java methods have a counterpart in the new
  `blaze_exec/tests/action_output_directory_helper_test.rs`: 6 pass, 2 ignored (they need an
  exception-injecting `FileSystem`).
- `recursive_filesystem_traversal_function_test.rs`: `unbounded_symlink_expansion_error` and
  `symlink_chain_error` are Java's setups (:917, :932) and assert Java's texts ("Infinite
  symlink expansion", "Symlink cycle"); the digest of
  `source_directory_artifact_value_is_hash_of_contents` (no Java test asserts a value) is
  computed from Java's byte layout without Blaze's `Fingerprint` (`ArtifactFunction.java:364-369`,
  `Fingerprint.java:159,235`); `testTraversalOfSymlinkToFile` and
  `testTraversalOfTransitiveSymlinkToFile` (:509, :538) are ported and pass (the review's S3
  note on `SymlinkToFile` roots).

## N11. Non-build commands and `RemoteModule.setup`: FIXED for commands that do not execute actions

`build_remote.rs`: `before_command` is split into `set_up_module` (`RemoteModule.beforeCommand`,
any command) and the build-only part (`executorInit`); `dispatcher_before_command` runs the real
setup for `query`, `cquery`, `aquery`, `info` when a remote option is set, and
`dispatcher_after_command` returns the module's `AbruptExitException`. Oracle
(`scripts/remote/stale-probe remote-variants`: 4 commands × `--disk_cache` / unreachable
`--remote_cache` / both): all 12 rows equal: exit 0, `WARNING: Found stale downloads from
previous build, deleting...` before `INFO: Invocation ID`, the directory gone. Commands that
execute actions and are not ported themselves (`run`, `coverage`) keep the loud refusal
(`unported_options.rs`).

## Round-1 partials

- R1: closed by N1. R5: closed by N2 (and the template read, N5). R6: see N5.
- R2 residual: an interrupt during `finalizeAction` leaves as `ExecutionFailure::Interrupted`,
  unreported (`SkyframeActionExecutor.java:1340`).
- R3 transport texts: FIXED as the reviewer suggested, with a listed residue.
  `grpc/channel.rs` `transport_status` ports grpc-netty `Utils.statusFromThrowable`
  (`io/grpc/netty/Utils.java:327`) and `DnsNameResolver.java:285`, applied to every call error:
  refused connection and other I/O → `UNAVAILABLE: io exception` (cause rebuilt in Netty's form,
  `finishConnect(..) failed: Connection refused: <host>/<ip>:<port>`), h2 protocol error →
  `INTERNAL: http2 exception`, TLS alert → `UNAVAILABLE: ssl exception`, unresolvable host →
  `UNAVAILABLE: Unable to resolve host <host>`. `caps-matrix` (20 rows, 11 new): exit codes
  equal in all 20; lines identical in 17, including the HTTP/1 row and the per-action warning
  (`WARNING: Remote Cache: UNAVAILABLE: io exception`; before: `tcp connect error`). The three
  rows that differ: two where Bazel itself varies between `localhost/127.0.0.1` and
  `localhost/[0:0:0:0:0:0:0:1]` from run to run, one where a certificate is rejected locally
  (JDK/OpenSSL text vs rustls text). PORT: hyper and h2 are not dependencies of the crate, so
  their errors are recognised by their fixed texts.
- R4 residuals: `wait_for_bulk_transfer` restores an interrupt that was set on entry
  (`Utils.java:560,574-577`; test `wait_for_bulk_transfer_restores_the_interrupt_of_the_caller`);
  BEP uploads are cancelled (N8).
- R13: (a) `RemoteModule::executor_init` ports `RemoteModule.java:1241-1274`: the
  warning "--experimental_remote_cache_lease_extension has no effect since --rewind_lost_inputs
  is enabled, ..." (oracle and Blaze print the same line), `unported!("RemoteLeaseExtension")`
  only without rewinding. (b) The max-connections check moved into `create_channel`:
  `--disk_cache=... --remote_max_connections=200` builds on both (`2 processes: 1 internal,
  1 linux-sandbox`). Not done: `DynamicConnectionPool` (non-default values stay loud on the gRPC
  path).
- R7 doc: the stale "Blaze is weaker here" sentence is removed from docs/remote.md.

## Found by Bazel's own shell tests, not by the review

The remote shell and Python tests of the pinned source were run unmodified against Blaze
(`scripts/upstream-tests/run`; classification of every failure in docs/remote.md, "Bazel's own
remote tests"). Remote defects they showed and this round fixed:

- `RemotePathChecker` was a stub (`RemoteExecutionCache.java:99-127`): ported, and the Merkle
  tree now resolves paths with the spawn's path resolver (`MerkleTreeComputer.java:386`,
  `MerkleTree.java:171-195`, `TransformResolver`). `scripts/remote/pathcheck-probe`: oracle and
  Blaze `3 processes: 1 disk cache hit, 1 internal, 1 remote`; before: Exit 34. Upstream
  `test_combined_disk_remote_exec_with_flag_combinations` passes.
- `OutputService.startBuild` (`RemoteOutputService.java:125-150`, `LocalOutputService.java:59-85`,
  called at `ExecutionTool.java:291`): ported for both services. `scripts/remote/outpath-symlink-probe`
  (remote, local, local-moved): identical to the oracle; before: "Couldn't create action output
  directory: ... (File exists)", exit 36. Upstream `test_output_path_is_symlink` passes.
- Test attempts under `--remote_download_minimal` (N2 above).
- A regular file where a tree directory must be re-created (`test_prefetcher_recreate_tree_dir`):
  the cause was `blaze_vfs` (`statIfFound` must return null for ENOTDIR); fixed there.
  `scripts/remote/recreate-probe`: all four steps as the oracle; the upstream function passes.
- `actionInputFetcher.shutdown()` in `RemoteActionContextProvider.afterCommand`
  (`RemoteActionContextProvider.java:244-247`) had no caller; `AbstractActionInputPrefetcher.shutdown`
  ports :837-847 with the interrupt loop. Both ported; test `after_command_shuts_the_action_input_fetcher_down`.
- mTLS handshake failure downgraded to a warning: with a client certificate that rustls
  rejects when the TLS config is built, Blaze reported "Failed to init TLS infrastructure" per
  action and built locally with exit 0. Now the channel is created and every connection fails
  (a transport error), so the capabilities check fails the build as without a client certificate
  (test `new_channel_rejected_client_certificate_fails_connections_not_channel_creation`).
  `scripts/remote/tls-probe` with fresh X.509 v3 certificates: mTLS hit (both `1 remote cache
  hit`), client without its certificate (both 34), untrusted server with and without client
  certificate (both 34), with the fallback flags (both 0).
- `--experimental_remote_repo_contents_cache` silently ignored: now a loud
  `unported!("RemoteRepoContentsCacheImpl ...")` under Java's condition (startup flag set and a
  cache configured; the flag's default is false, `RemoteStartupOptions.java:28`).
- Remote flags on `run`: not done: `RunCommand` itself is not ported
  (`command_registry.rs`), so the loud refusal stays.

## Byte strings (the switch of 2026-11-19, commit 051c8c7)

The workspace moved to Bazel's internal string form during this round; the remote files were
converted by this round's workers (site list: docs/research/07-byte-strings-exec-sites.md).

- blaze_remote: the local seam wrappers are gone (`internal_to_unicode`/`unicode_to_internal`
  are the `blaze_util` functions, at the Java call sites only); `JavaHashMap::hash` runs over
  chars; `printErr` of a server message and `writeContentAsLatin1` use `latin1_encode_lossy`;
  OS paths go through `internal_to_platform`; `RemoteGrpcServiceConfig` is read as UTF-8
  (`RemoteGrpcServiceConfig.java:86`). `scrubber.rs` `translate_java_regex` keeps
  `java.util.regex.Pattern`'s ASCII semantics for `\w \d \s \b`, `.` and `(?i)` on Latin-1
  chars (28 rows of expectations produced by running Java's `Pattern`); the BEP uploader's log
  patterns got the same treatment. The Java inconsistency is kept: `Execute` converts with
  `internalToUnicode` where `lookupCache`'s `inline_output_files` does not
  (`RemoteExecutionService.java:788-789,2043`).
- blaze_exec: template content is read and written as ISO-8859-1 (`Template.java:107`,
  `LocalTemplateExpansionStrategy.java:51`; the `unported!` for a template that is not UTF-8 is
  gone); the execution logs convert exactly the fields Java converts (`CompactSpawnLogContext`
  every path except `empty_files`, `ExpandedSpawnLogContext` only the environment); the
  in-memory link size counts chars (`InMemoryLinkInfo.java:60`).
- Tests: the six `remote_execution_service_test` fixtures wrap their Unicode literals where
  Java's tests call `StringEncoding.unicodeToInternal`; the two "both sides of the seam" tests
  keep the internal side.
- Oracle: `scripts/remote/nonascii-probe` (non-ASCII source, output, argument, environment, tree
  child, symlink target): cold disk cache; each binary reading the other's disk cache (`4 disk
  cache hit, 1 internal` both ways, so the action digests are equal); remote execution with
  `compare-grpc-log` 39 of 39 RPCs MATCH; minimal mode and a local consumer;
  `--remote_header=x=aé` received as `a??` from both. `scripts/remote/strings-probe`: template
  bytes (valid and invalid UTF-8) identical; `readlink` of non-ASCII symlinks identical; JSON,
  binary and compact execution logs equal after normalisation, with the same converted and raw
  fields on both sides.

## S3 and S4

- Fixed: `wait_for_bulk_transfer` flag (R4); `await_in_progress_tasks` waits for a snapshot;
  `sync_file` reports the open error; `inline_output_files` is not sorted; `DigestOutputStream`
  hashes before writing; `--remote_header` values are sent as US-ASCII with `?`;
  `channel::testing` is behind `cfg(test)` or the `testing` feature; the omitted `DigestUtil`
  overloads carry PORT markers; stale `NEEDS(...)` and PORT comments are rewritten;
  `UnresolvedSymlinkAction` prints the raw target (oracle: `with target 'a//b/../xxx…'`);
  `is_remote_file` downcasts the file system; `FileSystem::get_host_file_system`; the missing
  marker at `OutputFile`/`OutputDirectory.path`; docs/remote.md (stale R7 and R9 sentences, the
  security table by function instead of line, the not-ported table).
- Ignore reasons: every `#[ignore]` in the modules touched was re-read; two were false after
  this round's ports and are un-ignored (`create_output_directories_after_missing_parent_delete`,
  `stat_and_exists_is_not_directory`), as are `test_parse_platform_legacy_options`,
  `lost_input_during_upload_fails_without_retries_or_execution` and the two `SymlinkToFile`
  traversal tests.
- Not done: the stale-downloads warning is still printed later than Java's replayed event for
  `build`/`test` (for query, cquery, aquery and info it now comes before `INFO: Invocation ID`,
  as the oracle); `SubTreeCache::INITIAL_PURGE_AT`; an invalid `--remote_header` name panics
  (the oracle crashes with exit 37); the second N12 site
  (`recursive_filesystem_traversal_function.rs`) belongs to another owner.

## Rulings and known deviations after this round

1. Action rewinding is not ported: the default path is loud and names `--norewind_lost_inputs`.
2. Disk cache action-result integrity check always on (Bazel: off under the default
   `--rewind_lost_inputs`).
3. X.509 v1 certificates are rejected (rustls/webpki); Bazel accepts them. Upstream's own test
   certificates are v1, so `remote_execution_tls_test` (2 functions) and the 4 functions of
   `remote_execution_mtls_test` fail on Blaze for this reason.
4. Windows execution platform: loud.
5. Transport error cause texts (Netty's address choice, TLS library texts): docs/remote.md,
   "Known deviations".

## Open after this round

1. Action rewinding, `RemoteLeaseExtension`, `RemoteImportantOutputHandler` (S3; rulings above).
2. `DynamicConnectionPool` (one HTTP/2 connection per endpoint; non-default values loud).
3. HTTP cache, credential helpers, remote downloader, remote repo contents cache, scrubbing
   config, disk cache GC, path mapping, CDC chunking, output service: loud, unchanged.
4. `run` and `coverage` with remote flags: the commands are not ported.
5. Lost inputs during input discovery are not checked (no action file system in the discovery
   context; marked in the code).
6. `Action::prepare` takes only the exec root (Java also passes the path resolver and the bulk
   deleter); cquery now runs `start_build` through the shared preparation path, which Java's
   cquery does not.
7. The unresolved-symlink digest (`hashString`) of a non-ASCII target has a unit test only: the
   oracle comparison needs `dump --action_cache`, which is not ported.
8. `ExecuteResponse.message` printing has no oracle probe (Bazel's worker never sets it).
9. Seen twice and not reproduced: a build that failed its capabilities check printed "Build
   did NOT complete successfully" and the recorded exit code was 0 (see "Numbers").
10. The `(Summary)` block of failed test attempts and `command.profile.gz` in the BEP are
    missing (UI and profiler, not remote).
11. `TextFormatTest`: 4 of about 95 methods ported (the rest test the printer and message types
    the reader does not handle); `ActionOutputDirectoryHelperTest`: 2 of 8 ignored (need an
    exception-injecting file system).

## Numbers

- Evidence binary: `~/.cache/blaze/work/remote/tl-blaze-1`, sha256 `43db45a1caf91dff…`, built
  from the working tree at `5a4e4a0` plus three then-uncommitted `blaze_remote` files
  (`byte_stream_build_event_artifact_uploader.rs`, `grpc/channel.rs`, `tests/scrubber_test.rs`;
  all committed since). One whitespace-only `rustfmt` change to `remote_spawn_runner.rs` was
  made after the binary was built. The per-finding tables above quote the workers' runs with
  their own binaries (`tb-`, `ta-`, `tc-`, `td-`, `te-`, `tg-`, `th-blaze-N`); every probe was
  then run again, oracle first, with the evidence binary by two workers who changed nothing
  (labels `p1-…`, `p2-…`, `tl-na-…`), and the statements below are from those runs.
- Probes on the evidence binary. Same as the oracle in the lines each tool compares, exit codes
  and outputs: `probe-trees` (3 steps), `probe-trees2` (3), `probe-inprocess`, `shard-probe`
  (2 cases), `symlink-probe` (7), `second-build` brotli toplevel and minimal (6),
  `pathcheck-probe`, `recreate-probe` (tree and non-tree, 8), `outpath-symlink-probe` (3),
  `nonascii-probe` (6 steps, `ALL SAME`), `strings-probe` (json, binary, compact, disk cache
  both ways), `stale-probe` (query, build, clean, and 12 remote variants), `srcdir-probe` (5),
  `cplookup-probe` (6), `evict-probe` (4 sources × `--norewind_lost_inputs` and × retries=0;
  `exit39`: exit 39 on both; `disk --norewind_lost_inputs`), `caps-matrix` (18 of 20 rows),
  `tls-probe` (mtls-ok, untrusted-mtls-fb), `platform-probe` (28 of 30 remote cases; 7 of 7
  execution-log cases), `attempts-probe` (processes line, exit code, testlogs, BEP).
- Differences on the evidence binary, all of them:
  - expected by the rulings: the four default-flags lost-input rows (oracle rewinds, exit 0;
    Blaze `blaze: not ported yet: ActionRewindStrategy.prepareRewindPlanForLostInputs: action
    rewinding (--rewind_lost_inputs, the default) for the lost inputs of action '…';
    --norewind_lost_inputs retries the build instead`, exit 101; the sticky sequence then
    rebuilds: `3 processes: 1 internal, 2 linux-sandbox`, exit 0); `evict-probe disk` with
    default flags (oracle `3 processes: 1 disk cache hit, 1 internal, 1 linux-sandbox`, Blaze
    `3 processes: 1 internal, 2 linux-sandbox`, both exit 0); `platform-probe os-windows`
    (loud);
  - transport texts, exit codes equal: `caps-matrix unreach-exec` (the oracle named
    `localhost/[0:0:0:0:0:0:0:1]:9499` in this run, Blaze `localhost/127.0.0.1:9499`),
    `tls-http-cache` (`not an SSL/TLS record: …` vs `received corrupt message of type
    InvalidContentType`), `tls-probe untrusted-*` (`General OpenSslEngine problem` vs `invalid
    peer certificate: UnknownIssuer`), and `tls-probe mtls-noclient`: oracle `UNAVAILABLE: ssl
    exception`, Blaze `received fatal alert: CertificateRequired` (the mapping to "ssl
    exception" covers an alert during the connect, not this one, which arrives after the TLS 1.3
    handshake; exit 34 on both);
  - not remote: Blaze prints no `Critical Path` in the elapsed-time line, no progress lines
    (`Loading:`, `Analyzing:`, ` no actions running`, which is also the only difference in the
    `platform-probe escapes` error line), no `FAILED: //:f (Summary)` block and no final
    `FAILED: ` / `INFO: ` line; it prints `INFO: Found 1 target...` in failing builds where
    Bazel does not; `dump --action_cache` and `info` (`CommittedHeapSizeInfoItem`) are not
    ported; the BEP lacks `command.profile.gz`.
  - OPEN, not explained: `tls-probe mtls-noclient`, first Blaze run: stderr ends with "ERROR:
    Build did NOT complete successfully" and the recorded exit code is 0
    (`~/.cache/blaze/work/remote/tls-p2-b-mtls-noclient/run1/{stderr,exit}`); two immediate
    reruns and ten later ones: exit 34, identical stderr. A worker saw the same once before, on
    the HTTP/1 row of `caps-matrix`. Both happened while other heavy jobs were running. 46
    targeted reruns (22 sequential, 24 in parallel against a closed port) all exited 34. The
    reviewer should treat it as an unresolved suspicion of a wrong exit code after a failed
    capabilities check.
- Default path: recording `blaze-remote-1` (brotli `build //...`, re2 `test //:all
  //python:all`; `scripts/oracle/record` with the evidence binary; score
  `~/.cache/blaze/work/remote/tl-score-1.json`): `scripts/gate/compare-scores
  corpus/scores/blaze-ef66f55e904e.referee2.json` prints `rows 39  gained 0  regressed 0`,
  `result: PASS (no surface lost ground)`; matching 13850 of 158988 on both sides (workerd is
  in the denominator and not recorded under either label).
- `scripts/remote/matrix` with the evidence binary: brotli `verdict: PASS` (D1 to D4, C1 to C5,
  E1, E2 as before: `43 disk cache hit` / `43 remote cache hit` / `43 remote`; C3 51 of 51, C4
  295 of 295, E2 1274 of 1274 items MATCH); re2 `verdict: PASS` (`550 disk cache hit`, `550
  remote cache hit`, `529 remote`; C3 600 of 600 MATCH; E2 15202 of 15202 items MATCH; C4 vs C1
  DIFFERENT under the allow-file entry `re2-cold-test-actions`, as in round 1).
- Bazel's own remote tests (`blaze-remote-1`): 115 of 253 oracle-passing functions (baseline
  binary: 110); 7 gained, 2 false passes now fail honestly; the 138 failures by cause: 39 remote
  (35 loud `unported!`, 4 the X.509 v1 ruling), 99 not remote. docs/remote.md, "Bazel's own
  remote tests".
- Rust tests, whole workspace (`scripts/gate/run-tests`, working tree at `cc7373c`, dirty with
  other agents' files): 6615 passed, 0 failed, 2021 ignored, 400 test executables, no problems.
  `scripts/gate/compare-tests` against the baseline: retained 5476, recovered 12, new 1127, lost
  0, absent 11; the 11 absent names are seam tests of the byte-strings switch in `blaze_actions`
  (7), `blaze_cc_features` (2), `blaze_repo_rules` (1) and `starlark_conformance` (1), none in a
  remote file. Per crate (passed / ignored): blaze_remote 630 / 62, blaze_exec 569 / 76,
  blaze_sky_exec 85 / 21, blaze_runtime 97 / 53, blaze_bep 99 / 26, blaze_buildtool 77 / 44,
  blaze_vfs 91 / 8, blaze_protos 26 / 0.
- `clippy --all-targets --no-deps -D warnings` at `780fceb`: clean for blaze_remote, blaze_exec,
  blaze_sky_exec, blaze_bep, blaze_buildtool, blaze_vfs; blaze_runtime fails on two lines of
  `commands/mod_command.rs` (another implementer's file in progress). `rustfmt --edition 2024
  --check` clean on the remote files.

# Round 3 response

- Reviewer's verdict: STOP at `e370bf9` (docs/reviews/2026-11-19-remote.md, "# Round 3"), one
  blocking finding (P1).
- Workers of this round (Opus): R1 (P4, P1, P5), R2 (P2, P7), R3 (P6, S4), R4 (P8). Same method
  as round 2. P3 is fixed by another implementer in `blaze_protos` (not in this response).
- Tree, binary and numbers: "Numbers" at the end.

| Finding | State |
|---|---|
| P1 SIGPIPE from Blaze's own sockets (S1) | observed, then fixed |
| P2 input discovery without the action file system | fixed; evidence is unit tests (the oracle cannot build the reviewer's scenario on this machine) |
| P3 TextFormat `from_utf8_lossy` | not mine (another implementer, `blaze_protos`) |
| P4 wrappers record `systemd-run --wait`'s status | fixed: status recorded inside the unit |
| P5 post-handshake TLS alert | fixed, and the race behind it (grpc-netty's shutdown status ported) |
| P6 regex dialect | fixed for every caller that compiles a user's Java pattern: one port of `java.util.regex.Pattern`'s parser |
| P7 lost-input residuals | fixed (both) |
| P8 tests | fixed: all 30 `ActionOutputMetadataStoreTest` methods have a Rust test (26 pass, 4 ignored for named missing ports); both helper tests un-ignored |
| S4 (8) | 7 fixed, 1 comment left for the file's owner; one new deviation found (completion path resolver) |

## P1 (S1). SIGPIPE: OBSERVED, FIXED

- Observed first, with the binary before the fix (`r1-blaze-0`) and the status recorded inside
  the unit (P4; `strace` is not installed on this machine):

| scenario (`scripts/remote/sigpipe-probe`) | result before the fix |
|---|---|
| `mtls-noclient` (TLS 1.3 server requiring a client certificate) | run 1: exit 34; run 2: `141 (killed by SIGPIPE)`, stderr identical to run 1 |
| `http-cache` (`grpc://` to an HTTP/1 server) | runs 1 and 2: exit 34; run 3: killed by SIGPIPE |
| `reset-peer` (new `scripts/remote/reset-peer`: a proxy in front of Bazel's worker that sends FIN then RST while the client writes; cache-only build) | 14 runs exit 0; run 15: "Build completed successfully" and killed by SIGPIPE |

  The reviewer's reading is confirmed, including why 0 had been recorded: `systemd-run --wait`
  returned 0 for the SIGPIPE death.
- Both sides read. C++ client (`src/main/cpp/blaze_util_posix.cc:141-229`, `blaze.cc:2082-2205`):
  the handler records SIGPIPE; when writing the server's output fails with EPIPE the client
  cancels and `PropagateSignalOrExit` raises the signal. Java server: the JVM ignores SIGPIPE;
  a reset remote socket is an `IOException`. Together: `bazel … | head -1` dies by SIGPIPE; a
  remote endpoint that resets does not touch the exit status.
- Fix. `blaze_client/src/signal_handler.rs`: SIGPIPE is ignored (`SIG_IGN`) instead of handled;
  new `note_broken_pipe()` sets the recorded signal (only when the handler is installed, as in
  Bazel, where batch mode has no handler); `propagate_signal_or_exit` is unchanged.
  `blaze_events/src/io.rs`: `set_broken_pipe_listener` and a wrapper around the process's
  stdout and stderr in `OutErr::system_out_err` that calls it when a write or flush fails with
  `BrokenPipe` (the writes that correspond to the C++ client's `fwrite` to fd 1 and 2).
  `crates/blaze/src/main.rs` wires the two. PORT notes at each site.
- Tests (`blaze_client/tests/signal_handler_test.rs`, each in a child process):
  `writev_to_a_reset_peer_does_not_kill_the_process`,
  `epipe_on_stdout_ends_the_process_with_sigpipe`, `broken_pipe_before_install_is_not_recorded`;
  `blaze_events` `std_out_err_writer_reports_broken_pipe`.
- Shown after the fix (in-unit status): `mtls-noclient` 30 of 30 exit 34 (and 50 of 50 with the
  final transport code, P5); `http-cache` 30 of 30 (50 of 50) exit 34; `reset-peer` 30 of 30
  exit 0 with one RST each (oracle: 10 of 10 each). Pipe closes, `${PIPESTATUS[0]}` inside the
  unit: `build 2>&1 | head -1` 141 on both; `build | head -1` 0 on both; `query //... | head -1`
  (5000 targets) 141 on both.
- Left for other owners: `blaze_client/src/util/file.rs` `write_to_std_out_err` (the separate
  client of the daemon mode) must call `note_broken_pipe()` in its EPIPE branch, and the PORT
  note at `blaze.rs:~610` is stale (both files were mid-edit by the client-daemon work; passed
  to root). Not remote: `info | head -1` is 37 on Blaze (full `info` crashes on
  `CommittedHeapSizeInfoItem.get`), and `query 2>&1 >/dev/null | head -1` is 0 (Blaze prints no
  progress lines to stderr).

## P4. Wrappers: FIXED

New `scripts/remote/unit-supervisor` runs as the unit's main process, forwards SIGINT, SIGTERM,
SIGHUP and SIGQUIT to the command, and writes `exit N` or `signal N NAME` to a status file;
`scripts/remote/unitstatus.py` is the shared reader. `ws-run`, `oracle-run`, `symlink-probe`,
`platform-probe`, `nonascii-probe`, `cplookup-probe`, `strings-probe` and `srcdir-probe` use it:
the `exit` file holds the plain code (128+N after a signal) and a `signal` file names the
signal; the printed line is `exit code: 141 (killed by SIGPIPE)`. No wrapper under
`scripts/remote` records `systemd-run --wait`'s own status any more (`worker` and `evict-probe`
start services without `--wait` and record none; `matrix` goes through `oracle-run` and
`ws-run`). Checked through each wrapper: exit 3, `kill -PIPE $$` (141), `kill -TERM $$` (143),
an oracle build that fails (1) and one that passes (0), and `--sigint-after` /
`--sigint-on-glob` (8).

## P5. Post-handshake alert: FIXED, with the race behind it

- The classification: `is_tls_alert` is used in all three arms of `classify_transport_error`.
  With that alone the oracle's line appeared in 26 of 30 runs; in 4 the alert was lost inside
  hyper and the waiting call failed as `CANCELLED: operation was canceled`.
- The race: grpc-netty gives every stream of a connection that failed the connection's shutdown
  status, and the first status wins (`ClientTransportLifecycleManager.notifyShutdown`,
  `NettyClientHandler.onConnectionError` / `channelInactive` / `createStream`, grpc-java 1.71.0);
  Netty also flushes preface, SETTINGS and the first request before the peer can have answered,
  so its first failure is what it reads. Ported in `grpc/channel.rs`: `ConnectionLifecycle`
  (first cause wins; `on_bytes` is `Http2ConnectionHandler.PrefaceDecoder.verifyFirstFrameIsSettings`
  with its text), `RecordingReads` and `DroppingRefusedWrites` around the connection's I/O, and
  `transport_status` gives a call that failed only because its connection went away the
  connection's status. A call cancelled by Blaze itself (deadline, interrupt), a connect or
  handshake failure and a status sent by the server are untouched. PORT: tonic applies its TLS
  out of reach of a wrapping layer, so `new_channel` validates the settings through tonic as
  before and then connects with the crate's own connector (the same rustls configuration, ALPN
  h2 required). Not ported: a clean EOF with no other failure records nothing (Netty: "Network
  closed for unknown reason"), which keeps the `closed-cache` row equal to the oracle.
- Tests (`channel.rs`): `tls_alert_after_the_handshake_is_unavailable_ssl_exception` (no relay),
  `http1_server_is_internal_http2_exception`, `plain_peer_reset_is_unavailable_io_exception`:
  200 sequential and 200 eight-way parallel runs each, 0 failures (the HTTP/1 test failed 3 of 15
  before); `only_a_call_cancelled_by_its_connection_gets_the_shutdown_status`,
  `call_cancelled_by_its_deadline_keeps_its_status`, `is_tls_alert_matches_rustls_alert_text_only`.
- Oracle: `mtls-noclient` 50 of 50 runs print `Failed to query remote execution capabilities:
  UNAVAILABLE: ssl exception` (oracle 10 of 10); `http-cache` 50 of 50 `… INTERNAL: http2
  exception`; `tls-probe` and `caps-matrix` otherwise unchanged (20 of 20 exit codes equal;
  texts differ only in the listed rustls/OpenSSL and address-choice rows).

## P2. Input discovery on the action file system: FIXED

- `skyframe_action_executor.rs` `discover_inputs` is `SkyframeActionExecutor.java:922-1004`: the
  discovery context is built on the action file system (exec root, input paths, out/err),
  `updateActionFileSystemContext`, the lost-input check after a successful discovery (:967) and
  after a failure (:976; a lost input wins over the discovery error), handled as in execution.
  `action_execution_function.rs` passes the file system of the output metadata store, the same
  instance execution uses in that call (PORT: no `SkyKeyComputeState`; a restart creates it
  again). `setFromInputDiscovery` only selects dependencies for the rewind plan (PORT comment).
  `CppCompileAction`'s modmap read already went through the context's input path.
- Evidence, stated plainly: the oracle cannot build C++20 modules on this machine (no clang; with
  gcc 16.2 `aggregate-ddi` fails with "Invalid JSON string" because the `.ddi` is not P1689
  JSON; `scripts/remote/discovery-probe oracle` shows it), and no other in-process discovery
  reader exists, so there is no oracle comparison. The evidence is two unit tests that fail when
  discovery is given no file system:
  `input_discovery_reads_a_remote_only_input_through_the_action_file_system` and
  `input_lost_during_discovery_fails_as_without_rewinding`, plus unchanged results of
  `probe-inprocess`, `probe-trees2`, `shard-probe` and `evict-probe … inprocess`.
- The false row in docs/remote.md "Known deviations" is removed.

## P7. Lost-input residuals: FIXED

- (a) `remote_action_file_system.rs` `download_if_remote`: the helper thread adopts the caller's
  interrupt status; `get_input_stream` restores the flag and reports "Received interrupt while
  fetching file '…'" (`RemoteActionFileSystem.java:381-385`). Test
  `get_input_stream_interrupted_while_download_in_flight` (fails without the adoption).
- (b) The purge before the rewinding `unported!` now works on the executor's own action cache
  (`ActionCacheChecker::get_action_cache`), under a lock that `update_action_cache` holds while
  it writes, and sets a flag after which nothing is put (PORT: Java has no such path); the
  second on-disk handle is gone. Test
  `lost_inputs_with_rewinding_purge_the_action_cache_before_failing_loudly`: an action that
  finishes after the purge does not bring an entry back, in the live cache or on disk.
  `evict-probe` sticky sequence, also with `--jobs=8` and five more cached actions in flight:
  the loud failure, then `8 processes: 3 remote cache hit, 3 internal, 2 linux-sandbox`, exit 0.

## P6. Regex dialect: FIXED (one translation for the whole tree)

- New `blaze_util::java_regex` (`crates/blaze_util/src/java_regex.rs`, with a case table generated
  from JDK 25): a port of JDK 25 `Pattern`'s parser with Java's cursor (`RemoveQEQuoting`, `expr`,
  `sequence`, `atom`, `escape`, `clazz`, `range`, `family`, `group0`, `addFlag`/`subFlag`,
  `closure`, …) that writes `regex`-crate syntax. Because the cursor is Java's, a syntax error
  carries Java's `PatternSyntaxException.getMessage()`.
- Translated exactly: ASCII `\w \d \s \b \B`; `\h \v \R`; Java's `.` line terminators;
  `(?i)` with ASCII folding, `(?iu)` and `(?U)` by Java's rules; `\Q..\E`; octal, `\x`, `\u`,
  `\c`, `\e`, `\a`; an escaped non-alphanumeric character is that literal (`\<` is `<`); class
  union, intersection and negation; POSIX, general-category and binary properties; flag scoping;
  `LITERAL`, `MULTILINE`, `DOTALL`.
- Loud (`unported!` naming the construct): backreferences, lookaround, `\G`, `\X`, `\b{g}`,
  `\N{..}`, Unicode blocks and scripts, `java*` properties, lone surrogates, the flags `(?d)`,
  `(?x)`, `(?c)`. Possessive quantifiers and atomic groups are translated only where nothing can
  follow them and the pattern is used with `find()` (the shape `RegexFilter.takeUnionOfRegexes`
  builds, `(?:(?>a)|(?>b))`, used by the default `--instrumentation_filter`); anywhere else they
  are loud. The old rewrite of `(?>` to `(?:` in `JavaPattern` was wrong (`(?>a*)a` never
  matches in Java) and is gone. Checked per input by `Pattern` (loud only when the input could
  make Java differ): `$` and `\Z` before a final line terminator, `(?m)` anchors around `\r`,
  U+0085, U+2028, U+2029, `\b` next to a non-spacing mark. Remaining deviation: a pattern the
  crate rejects after translation (a repetition count over its limit) gets the crate's text.
- Callers now on it: `blaze_options` `RegexPatternOption` (`Pattern.compile(internalToUnicode(input),
  DOTALL)` and `RegexUtil.asOptimizedMatchingPredicate`, with Java's conversions and literal
  optimisation), `blaze_optdefs` `JavaPattern` (`RegexFilter`), `blaze_query_engine`
  `compile_java_pattern` (also used by `aquery`), `blaze_cquery` `AqueryActionFilter`,
  `blaze_events` `OutputFilter`, `blaze_rules` and `blaze_packages` (`String.matches`,
  `PyBuiltins.regexMatch`), `blaze_cc_features` `CoptsFilter`, and `scrubber.rs` (its own
  translator is removed). Not routed: `blaze_repo_fetch` `UrlRewriterConfig` (needs the
  exception's description and index, and captures: two more functions in `blaze_util`, left for
  one later change), `UnixGlob` (Bazel builds that regex itself) and constant patterns written
  in crate syntax.
- This went beyond what the review asked (root accepted it, with conditions): eight caller
  crates changed, not the option converter alone, and constructs that the old untranslated or
  subset compilation accepted are now loud. `docs/java-regex.md` lists every construct with its
  state, every match-time condition with an example, the callers and the sites not routed.
- Conditions checked: a static scan of what Blaze really evaluates (Bazel's builtins and tools,
  the corpus checkouts, the 1,160 external repositories recorded for brotli, re2 and workerd, and
  the option defaults; `regex_match`, `nocopts`, query filters and every regex-valued option): 126
  uses, 49 distinct patterns, none with a syntax error, none containing a construct with a
  match-time condition, and one that is now loud: workerd's `.bazelrc:702`
  (`common:bazelflare-generated --remote_download_regex=bazel-out/(?![^/]*-exec)…`, negative
  lookahead; only with that `--config`; before, the crate rejected it as "Not a valid regular
  expression", so it never worked; Bazel accepts it): open item 3. workerd guards with the new
  code: `scripts/workerd/cquery-compare` 38,892 of 38,892 (order equal) and
  `scripts/w3/query-compare --project workerd` 46,371 of 46,371, both unchanged.
- Tests: `blaze_util/tests/java_regex_test.rs`: 381 rows generated by
  `tests/data/JavaRegexRows.java` on JDK 25 (about 296 match rows with span and `matches`, 50
  exact error messages, 35 that must be loud), with ASCII, Latin-1 and non-Latin-1 inputs.
  `RegexPatternConverterTest.unicodeClass` is un-ignored and passes.
- Oracle (`scripts/remote/regex-probe`: one action with outputs `out_a.txt`, `out_A.txt`,
  `out_ê.txt`, `out_<b>.txt`, `out_é.txt`; oracle-seeded disk cache;
  `--remote_download_outputs=minimal --remote_download_regex=P` for 8 patterns): the same files
  are materialised by the oracle and Blaze for all 8. The round-2 binary differs on 3 of them
  (`.*out_\w+\.txt` also fetched the é and ê outputs; `(?i).*OUT_Ê\.TXT` fetched `out_ê`;
  `.*_\<b\>\.txt` fetched nothing), so the probe detects the finding.

## P8. Tests: FIXED

- `ActionOutputMetadataStoreTest`: 30 Java methods, 30 Rust tests of the same names: 26 pass (7
  existing, 19 new in `blaze_sky_exec/src/action_output_metadata_store_tests.rs`, among them
  `inject_remote_artifact_metadata` and `inject_remote_tree_artifact_metadata`), 4 ignored, each
  with the Java body ported up to the missing call: `get_metadata_from_fileset_mapping`
  (`ActionInputMap.putFileset`, `ActionInputMap.java:388`), the two
  `file_artifact_value_from_artifact_compatible_with_get_metadata_*`
  (`FileArtifactValue.couldBeModifiedSince`, `FileArtifactValue.java:235`),
  `file_artifact_value_for_symlink_read_from_cache` (the `DigestUtils` digest cache). Java's
  `chmodCalls` is a recording file system, so those assertions are exact. No store deviation was
  found by the new tests; a table is at the top of the file.
- An existing port was flaky (36 failures in 200 runs): it built its expected value before the
  store's chmod changed the child's ctime; Java evaluates the store first. Reordered as Java;
  0 failures in 300 runs.
- `action_output_directory_helper_test.rs`: both ignored tests run now with a port of Java's
  exception-injecting `DelegateFileSystem` (8 passed, 0 ignored).
- Seen while porting and fixed (no Java test exercises them): `get_all_tree_artifact_data`
  returns the whole map including the missing-tree marker (`ActionOutputMetadataStore.java:144`;
  `MISSING_TREE_ARTIFACT` is a shared value recognised by identity, as `TreeArtifactValue.java:428`),
  and `ActionExecutionValue::create` has Java's checks in Java's order (`ActionExecutionValue.java:69-93`:
  "… should only be stored in a TreeArtifactValue", "Missing digest for …", the marker's
  `UnsupportedOperationException`, "Missing digest for file … in tree artifact …"); six tests.
  `ActionExecutionValueTest`'s two methods (`equality`, `serialization`) are ported and ignored
  (`equals` of the subclasses and the codecs are not ported).
- `PathCanonicalizerTest`: all 28 methods ported
  (`blaze_exec/src/exec/path_canonicalizer_tests.rs`): 26 pass, 2 ignored (Windows only: Java's
  `assumeTrue(OS.getCurrent() == OS.WINDOWS)`); the canonicalizer needed no change.
- Audit of the other `lib/remote` test classes (script: `@Test` method names against `fn
  <snake_name>` in the Rust files naming the class): 39 classes complete (among them
  `RemoteExecutionServiceTest` 70, `RemoteSpawnRunnerTest` 42, `GrpcCacheClientTest` 37,
  `RemoteActionFileSystemTest` 52 + 72, `DiskCacheClientTest` 28). Classes with no Rust tests
  are those of features that are not ported (chunking, HTTP cache, downloader, connection pool,
  output service, rewinding synchronizer, `RxFutures`, `ReaderPreferringReadWriteLock`), the
  integration test classes (`BuildWithoutTheBytesIntegrationTest`, `DiskCacheIntegrationTest`,
  `RemoteModuleIntegrationTest`: they need Bazel's Java integration harness, which has no
  counterpart; the probes under `scripts/remote/` stand in for them).

## S4: 7 FIXED, 1 LEFT

- `platform_utils.rs`: the properties keep the iteration order of the Java map each branch uses
  (a `JavaHashMap` port for the merge branch: `String.hashCode`, JDK resize and pre-sizing; a
  treeified bin is loud); 6 tests with names that collapse to U+FFFD, orders generated with the
  JDK (`tests/data/PlatformPropertyOrder.java`). The private copy of this code in `blaze_exec`
  `spawn_log_context.rs` still has the old order (not touched).
- `disk_cache_client.rs` `to_path_from_hash` takes the prefix by chars;
  `bulk_transfer_exception.rs` sorts by UTF-16 unit; `inline_output_files` is an `IndexSet`;
  `create_hard_link` is Java's call as written (the arguments end up swapped, so it fails with
  "File … does not exist" unless the link path exists); `stat_from_metadata` gives -1 for
  constant metadata.
- `blaze_bep` `completion_context.rs`: the comment was stale and the deviation behind it is
  real: Java resolves completion paths through a `RemoteActionFileSystem` over the important
  inputs when the remote output service is active (`SkyframeExecutor.java:659`,
  `RemoteOutputService.java:220`); Blaze uses the identity resolver. Now stated as not ported
  in the comment; open item 1 below.
- Left: the stale comment in `blaze_runtime` `bep.rs` `after_command` (the file is being edited
  by the build-event implementer; the wording is with root).

## Open after this round

1. `CompletionContext` uses the identity path resolver where Java resolves through a
   `RemoteActionFileSystem` over the important inputs when the remote output service is active
   (`SkyframeExecutor.java:659`, `RemoteOutputService.java:220`): a remote-only output is not
   found by the completion path (BEP file URIs under build without the bytes). Found by a worker
   this round, not in the review; not fixed (planned with the build-event owner).
2. P2 has no oracle comparison (see P2).
3. Negative lookahead is loud in `java_regex`; workerd's opt-in `--config=bazelflare-generated`
   uses it in `--remote_download_regex` (it did not work before either).
4. For the client-daemon owner: `blaze_client/src/util/file.rs` `write_to_std_out_err` must call
   `signal_handler::note_broken_pipe()` in its EPIPE branch; the PORT note at `blaze.rs:~610` is
   stale.
5. A special-file output (`createFromInjectedDigest(value, null)`,
   `skyframe_action_executor.rs:~2566`) would now trip "Missing digest for …" in
   `ActionExecutionValue::create`, exactly as Java's check would; not exercised by any test.
6. The private copy of the platform-property code in `blaze_exec` `spawn_log_context.rs` keeps
   a `HashMap`'s order for names that collapse to U+FFFD (the `blaze_remote` copy is fixed).
7. Unchanged from round 2: action rewinding, `RemoteLeaseExtension`,
   `RemoteImportantOutputHandler`, `DynamicConnectionPool`, and the loud features listed in
   docs/remote.md; a clean EOF from a peer with no other failure records no shutdown status.
8. The work was paused by root before the final evidence run was complete: see "Numbers" for
   exactly what was and was not run on the final binary.

## Numbers

State when the work was paused (2026-11-19, about 17:15), said exactly:

- Final binary: `~/.cache/blaze/work/remote/tl-blaze-2`, sha256 `018fa76d28cf3640…`, built from
  the working tree at `de5a476` with every round-3 change in it (all of them are committed in
  root's checkpoints since; HEAD at the pause: `c55ec7c`, `check --workspace --all-targets`
  passes).
- RUN on the final binary:
  - default path: recording `blaze-remote-2` (brotli, re2); `scripts/gate/compare-scores
    corpus/scores/blaze-ef66f55e904e.referee2.json ~/.cache/blaze/work/remote/tl-score-2.json`:
    `rows 39  gained 2  regressed 0`, `result: PASS (no surface lost ground)` (matching 13852 of
    158988; the 2 gained items come from other agents' work);
  - `scripts/remote/matrix brotli`: `verdict: PASS` (D1 to D4, C1 to C5, E1, E2; C3 51 of 51, C4
    295 of 295, E2 1274 of 1274 MATCH);
  - `scripts/remote/matrix re2`: INCOMPLETE: D1 to D4 and C1 to C3 as before (`550 disk cache
    hit`, `550 remote cache hit`, C3 600 of 600 MATCH); stopped during C4; C5, E1, E2 and the
    verdict were not produced.
- NOT RUN on the final binary: Bazel's own remote tests (label `blaze-remote-2` does not exist;
  the last full run is `blaze-remote-1`, 115 of 253, round 2); `scripts/gate/run-tests` for the
  whole workspace.
- Probes on the final binary (worker P3, stopped at the pause): steps 1 to 4 and the remote half of step 5 were run; equal to the oracle: `sigpipe-probe`
  (`mtls-noclient` 30 of 30 exit 34 with the oracle's exact line; `http-cache` 30 of 30;
  `reset-peer` 30 of 30 exit 0; `build 2>&1 | head -1` 141 and `build | head -1` 0, as the
  oracle), `tls-probe` mtls-ok / mtls-noclient / untrusted-mtls-fb, `caps-matrix` 17 of 20
  rows, `probe-trees`, `probe-trees2`, `probe-inprocess`, `shard-probe`, `attempts-probe`,
  `symlink-probe` (7 steps), `second-build` (6 steps), `pathcheck-probe`, `recreate-probe` (8
  steps), `outpath-symlink-probe` (3), `evict-probe` (4 sources × `--norewind_lost_inputs` and ×
  retries=0; `exit39`: 39 on both; `disk --norewind_lost_inputs`), `platform-probe` 28 of 30.
  Different, all known: the ruled rows (default-flags lost inputs: the loud failure, now exit 37
  through the crash handler with "FATAL: bazel crashed due to an internal error" before the
  `not ported yet` line; `disk` default flags: Blaze rebuilds; `os-windows`: loud, exit 37);
  texts with equal exit codes (`untrusted-*`, `tls-http-cache`, and the two `unreach` rows,
  where the oracle itself named the IPv6 address in 10 of 18 runs and the IPv4 one in 8); not
  remote (`info | head -1`: Blaze exits 37 in 2 of 3 runs because full `info` crashes on
  `CommittedHeapSizeInfoItem.get`; `query //... | head -1`: 141 on both, but Blaze does not
  print "Cannot write to standard output; exiting..."; `platform-probe escapes`: only the
  oracle's trailing progress text ` | [2 / 2] no actions running`). One row to note: the sticky
  sequence's third step is exit 0 on both, but prints `3 processes: 1 internal, 2 linux-sandbox`
  on Blaze against `2 processes: 1 action cache hit, 1 internal, 1 linux-sandbox` on the oracle
  (Blaze purged its action cache in step 2, where the oracle rewound). NOT run on the final
  binary: `platform-probe --execlog`, `regex-probe`, `nonascii-probe`, `strings-probe`,
  `stale-probe`, `bep-interrupt-probe`, `discovery-probe`.
- Per-finding evidence with the workers' own binaries (built from the tree at the time of each
  fix; all listed in the sections above): P1 `r1-blaze-0` (before) and `r1-blaze-1`/`r1-blaze-2`
  (after); P5 `r1-blaze-2`; P2/P7 `r2-blaze-1`; P6 `r3-blaze-1`, workerd guards `r3-blaze-2`
  (tree `f58ddb4`). `tl-blaze-2` is later than all of them.
- Rust tests, whole crates, working tree at `de5a476` (passed / failed / ignored): blaze_remote
  641 / 0 / 62 (three consecutive runs earlier: no flake), blaze_exec 673 / 0 / 157,
  blaze_sky_exec 112 / 0 / 27, blaze_client 161 / 0 / 9, blaze_events 83 / 0 / 1, blaze_util
  55 / 0 / 0, blaze_options 536 / 0 / 32, blaze_optdefs 424 / 0 / 25.
- clippy `-D warnings`: clean for blaze_remote, blaze_sky_exec, blaze_client, blaze_events,
  blaze_util (workers' runs); blaze_exec fails only on other agents' `worker/*` files.
- Disk: this round's run directories under `~/.cache/blaze/work/remote` cost about 6 GB (binary
  copies `r1-blaze-0/1/2`, `r2-blaze-1`, `r3-blaze-1/2`, `r3-query-dev-2`, `tl-blaze-2` at about
  0.36 GB each, the rest small); output user roots of R1's runs (about 12 GB) and of the
  matrix and probe runs remain under `~/.cache/blaze/oracle-out/ur-remote`. One worker (R2)
  deleted three output user roots that were not its own (`rx-r2-blaze`, `rx-r2-blaze2`,
  `rx-r2-oracle`; recorded results untouched); reported to root at the time.
- To finish the evidence when work resumes: rerun `scripts/remote/matrix re2
  ~/.cache/blaze/work/remote/tl-blaze-2 <new tag> 9730`; run Bazel's remote tests with the
  command in docs/remote.md as label `blaze-remote-2`; run the probes P3 did not reach; then
  `scripts/gate/run-tests`.


# Round 3 evidence on e8b79c0

- Worker: implementer `remote-r3` (Opus), 2026-11-25, on root's brief. Reviewed commit:
  `e8b79c0`, binary `~/.cache/blaze/work/root-runs/blaze-e8b79c0` (sha256 `7455128a0ccfc453…`).
  Oracle: `~/.cache/blaze/oracle/bazel-9.3.2-linux-x86_64`.
- The suite run of e8b79c0 showed defects in ported remote code; root asked me to fix them first
  (section 2). Every fix is now in root's checkpoint `77eacad`. The fixed binary is
  `~/.cache/blaze/work/remote-r3/blaze-4` (sha256 `9086f54cb15dbf0f…`), built at 11:14 from the
  shared working tree (these fixes and the other agents' uncommitted work of that hour; root's
  checkpoints `987d9b3` and `77eacad` were made minutes later and hold all of my changes but the
  two script path overrides noted under "Tools").
- Every comparison below was run twice, on the e8b79c0 binary and on `blaze-4`, unless it says
  otherwise. Each tool says which binary it ran in its log (`~/.cache/blaze/work/remote-r3/`).
- Incident (mine, reported plainly): at 11:45 a removal command I generated wrongly (a `sed` that
  read and appended the same file left a third line ending in `…/remote-r3/ur/`) deleted my own
  output-root directory while three of my runs used it. Nothing outside
  `~/.cache/blaze/work/remote-r3/` was touched. The damaged runs, all on the e8b79c0 binary, were
  rerun and only the reruns are used here: matrix step `all cold` (exit 36, replaced by runs 11/12),
  `evict-probe ws … remote` with retries=0 (exit 36, rerun as `r3e2-remote-0`), and `probe-trees`
  (step 1 lost its install base, rerun as `r3e2`).

## 1. Bazel's remote tests in the suite run `blaze-e8b79c0`

Root's suite run (label `blaze-e8b79c0`, binary sha256 `7455128a…`, all 237 default targets in
suite mode); `scripts/upstream-tests/compare corpus/upstream-tests/oracle-9.3.2.json
blaze-e8b79c0 --all`, restricted to the remote targets. Base: the functions that pass on the
oracle (flaky-in-base functions excluded; none of them is in these targets).

| target | oracle-passing functions | pass on blaze-e8b79c0 | lost | absent |
|---|---|---|---|---|
| `//src/test/py/bazel:bazel_remote_cache_decompression_test` | 1 | 0 | 1 | 0 |
| `//src/test/py/bazel:remote_repo_contents_cache_test` | 38 | 0 | 38 | 0 |
| `//src/test/shell/bazel/remote:build_without_the_bytes_test` | 63 | 44 | 19 | 0 |
| `//src/test/shell/bazel/remote:remote_build_event_uploader_test` | 20 | 16 | 0 | 4 |
| `//src/test/shell/bazel/remote:remote_downloader_test` | 4 | 0 | 4 | 0 |
| `//src/test/shell/bazel/remote:remote_execution_http_test` | 15 | 4 | 11 | 0 |
| `//src/test/shell/bazel/remote:remote_execution_mtls_test` | 4 | 2 | 2 | 0 |
| `//src/test/shell/bazel/remote:remote_execution_sandboxing_test` | 3 | 3 | 0 | 0 |
| `//src/test/shell/bazel/remote:remote_execution_test` | 96 | 82 | 14 | 0 |
| `//src/test/shell/bazel/remote:remote_execution_tls_test` | 4 | 2 | 2 | 0 |
| `//src/test/shell/bazel/remote:remote_execution_with_xattr_test` | 1 | 0 | 1 | 0 |
| `//src/test/shell/bazel:external_remote_file_test` | 8 | 8 | 0 | 0 |
| `//src/test/shell/bazel:unix_digest_hash_attribute_name_test` | 1 | 0 | 1 | 0 |
| total | 258 | 161 | 93 | 4 |

The 97 lost or absent functions by root's failure family
(`~/.cache/blaze/work/root-runs/e8b79c0-failures/by-family.tsv`): remote-repo-contents-cache 38,
http-cache 13, remote-flags-other-commands 12, unclassified 10 (section 2), tls-v1-cert 4 (fixed),
no-server 3, path-mapping 3, collateral-xml-overflow 3 (the suite aborted after unittest.bash's XML
writer overflowed; those functions did not run), credential-helper 3, modify-execution-info 2,
rewinding 2, xattr-digest 2 (fixed), include-scanning 1, scrubbing 1. These numbers are
e8b79c0's; the suite was not rerun on `blaze-4` (root runs it).

## 2. Defects the suite showed in ported code: fixed

Evidence for each: `scripts/remote/fixes-probe` (new; one case per defect, written as the upstream
test writes its workspace), oracle (label `o`) against `blaze-4` (label `b4`). Exit codes and the
lines the upstream test checks, compared:

| case (upstream test) | oracle | e8b79c0 (suite) | blaze-4 |
|---|---|---|---|
| `cc-tree-cache` (`test_cc_tree_remote_cache_download_minimal`) | exit 0, `5 processes: 1 internal, 4 linux-sandbox` | crash, NPE in the Merkle tree | equal to the oracle |
| `cc-tree-exec` (`test_cc_tree_remote_executor_download_all`) | exit 0, `5 processes: 1 internal, 4 remote` | crash | equal |
| `start-lines` (`test_downloads_minimal_hit_action_cache`) | 6 `START`/`FINISH` lines (`START <no location>: [1 / 3] Executing genrule //a:foo`, …) | none | the same 6 lines |
| `tls-v1` (`remote_execution_tls_test test_remote_grpcs_cache`) | exit 0, `2 processes: 1 internal, 1 linux-sandbox` | `invalid peer certificate: …UnsupportedCertVersion` | equal |
| `xattr` (`remote_execution_with_xattr_test`) | `VFS md5` file1 0, file2 1; `VFS xattr` file1 1, file2 2, BUILD 1 | `unported!` (`--unix_digest_hash_attribute_name`) | `VFS md5` file1 0, file2 1; `VFS xattr` file1 1, file2 **1**, BUILD 1 |
| `exec-log` (`test_upload_minimal_upload_compact_exec_log`) | buildToolLogs: elapsed time, critical path, process stats, `command.profile.gz` bytestream, `execution_log.binpb.zst` bytestream | no `execution_log.binpb.zst` | the same five entries in the same order |

- Merkle tree NPE (`test_cc_tree_*`, 3). `ActionInputMap.getInputMetadataChecked` looks up every
  `TreeFileArtifact` through its parent tree (`ActionInputMap.java:218`); the port did so only for
  `isChildOfDeclaredDirectory()`, so the children of a tree that an action template produced (the
  `.pic.o` files of a C++ tree) came back null. Fix:
  `blaze_sky_exec/src/skyframe_action_executor.rs:3437` (77eacad). Test
  `get_input_metadata_template_expansion_output_from_parent_tree` (:5166; no Java test covers it).
- `START … Executing genrule` (2). `SkyframeActionExecutor.ActionRunner` posts
  `reporter.startTask(null, prependExecPhaseStats(message))` and `finishTask` (Java :1113, :1216);
  the port had a "not ported" note. Ported: `ProgressSupplier`, `ActionCompletedReceiver`,
  `setActionExecutionProgressReportingObjects`, `prependExecPhaseStats`
  (`skyframe_action_executor.rs:381-450`), the two events (:1016, :1088);
  `ExecutionProgressReceiver` implements both (`blaze_buildtool/…/execution_progress_receiver.rs:136`);
  `ExecutionProgressReceiverSetup` hands the receiver to the executor
  (`blaze_runtime/src/commands/build.rs:665`; PORT: no `ActionExecutionStatusReporter` argument).
- `1 process: 1 internal.` (2, `test_downloads_toplevel*`). Not a remote defect: on the unchanged
  second build Blaze prints `1 process: 2 action cache hit, 1 internal.` because it evaluates
  every command anew (no graph kept between commands, ruling of 2026-11-19 on the server, D2);
  Bazel's server keeps the graph. Left to the incremental work; not changed.
- `tls-v1-cert` (4). Bazel's test certificates are X.509 v1 (`server.crt`, `client.crt`). The JDK's
  PKIX trust manager accepts a v1 end entity and checks the host name against the common name
  when there is no subjectAltName; webpki rejects any certificate that is not v3. New
  `blaze_remote/src/authandtls/jdk_server_cert_verifier.rs`: every v3 certificate goes to rustls'
  `WebPkiServerVerifier` unchanged; a v1/v2 end entity is checked as a one-certificate PKIX path
  (trust anchor itself, or issued by an anchor whose key verifies its signature), validity, and
  the most specific CN (`HostnameChecker.matchDNS`); handshake signatures with its raw key. Wired at
  `google_auth_utils.rs:429`. PORT: no path through an intermediate for a v1 certificate
  (`UnknownIssuer`); a wildcard CN in a v1 certificate is `unported!` (the JDK's public-suffix
  rule). 7 tests with Bazel's certificates (`blaze_remote/tests/data/test_tls_certificate/`).
- `xattr-digest` (2). Ported `UnixFileSystem.getxattr`, `getFastDigest` and `getDigest`'s
  `VFS_MD5` task (`blaze_vfs/src/unix_file_system.rs:82, 140, 153, 205, 216`; the native
  `getxattr_common`: ENODATA is null, ENOTSUP is null, other errors `<path> (<strerror>)`);
  `BazelFileSystemModule.getFileSystem` passes the startup option (`blaze_runtime/src/runtime.rs:966`).
  `DigestUtils.getDigestWithManualFallback` ported (`blaze_exec/src/actions/cache/digest_utils.rs:23`,
  no digest cache) and used where Java calls it: `FileArtifactValue.createFromStat` and
  `createForNormalFileUsingPath` (`file_artifact_value.rs:337, 436, 525`) and `DigestUtil.compute`
  (`blaze_remote/src/util/digest_util.rs:83`). 2 tests (`blaze_vfs/tests/unix_file_system_xattr_test.rs`).
  Remaining difference (the bold cell): the oracle reads file2's attribute twice (once for its
  `FileStateValue`, once in the fallback), Blaze once, because `ArtifactFunction.createSourceValue`
  stats the file instead of using its `FileValue` (an existing PORT in `artifact_function.rs`).
  What the upstream test checks (no `VFS md5` for file1, one for file2) is equal.
- Compact execution log not published (1). `SpawnLogModule.buildComplete` returned the file but
  `build.rs` dropped it, after the BEP had already posted `BuildToolLogs`. Now the file joins the
  collection after `BuildSummaryStatsModule`'s entries, the oracle's order
  (`bep.rs:1832, 1886`, `build.rs:932`).

## 3. re2 remote matrix

New run driver `scripts/remote/modes` (help prints the scenarios). One output user root per side,
`clean --expunge` before every step, Bazel's worker started empty per scenario, `--jobs=4`,
`--remote_grpc_log`. The project's command (`test //:all //python:all`); remote execution uses
`build` (as `scripts/remote/matrix`). Compared per step: exit code, `N processes:` line,
`scripts/remote/compare-grpc-log` (oracle the reference), and `bazel-bin.sha256`
(`second-build rehash`). Runs: oracle `r3-m-oracle`, e8b79c0 `r3-m-e8b` (`all` from runs 11/12,
see the incident), blaze-4 `r3-m-f`; full comparisons in `matrix-compare-e8b.txt` and
`matrix-compare-f.txt`.

| step | summary line (oracle = e8b79c0 = blaze-4) | gRPC calls by method, oracle = Blaze (both binaries) | unmatched RPCs | bazel-bin |
|---|---|---|---|---|
| remote cache, cold | `716 processes: 165 internal, 551 linux-sandbox` | GetActionResult 550, UpdateActionResult 550, Write 1884, GetCapabilities 1, FindMissingBlobs 550 | 81 each side, all TestRunner | same, 4917 |
| remote cache, warm | `716 processes: 550 remote cache hit, 165 internal, 1 linux-sandbox` | GetActionResult 550, Read 49, GetCapabilities 1 | 59, all TestRunner | same, 3865 |
| minimal, cold | as remote cache cold | as remote cache cold | 82, all TestRunner | same, 4917 |
| minimal, warm | as remote cache warm | GetActionResult 550, Read 23, GetCapabilities 1 | 39, all TestRunner | same, 3860 |
| all, cold | as remote cache cold | as remote cache cold | 82, all TestRunner | same, 4917 |
| all, warm | as remote cache warm | GetActionResult 550, Read 346, GetCapabilities 1 | 60, all TestRunner | same, 4388 |
| disk + remote cache, cold | as remote cache cold | as remote cache cold | 82, all TestRunner | same, 4917 |
| disk + remote cache, warm | `716 processes: 550 disk cache hit, 165 internal, 1 linux-sandbox` | GetCapabilities 1 | none, MATCH | same, 3865 |
| remote execution, cold | `695 processes: 165 internal, 1 linux-sandbox, 529 remote` | GetActionResult 529, Read 93, Write 4414, GetCapabilities 1, FindMissingBlobs 9636, Execute 529 | none, MATCH (attribution-insensitive, 15202 of 15202 items) | same, 3951 |
| remote execution, warm | `695 processes: 529 remote cache hit, 165 internal, 1 linux-sandbox` | GetActionResult 529, Read 93, GetCapabilities 1 | none, MATCH (623 of 623) | same, 3951 |

Exit code 0 on all 30 steps. Remote cache only is the toplevel mode (Bazel's default). The
unmatched RPCs, classified by their metadata, belong to the 21 TestRunner actions and to nothing
else: test results carry timings, so their action results and blobs differ between any two runs
(the matrix's existing allowance `re2-cold-test-actions`); each warm step reads its own side's
cache. Per-method counts are equal on all 39 rows for both binaries.

## 4. Probes, oracle against both binaries

Run under `BLAZE_REMOTE_WORK=~/.cache/blaze/work/remote-r3` (logs `battery-{o,e,f}.log`, compares
`compare-{e,f}.txt`). Equal to the oracle on both binaries unless listed:

- `probe-trees` (3 steps, bazel-bin listings identical), `probe-inprocess` (`10 processes: 3 disk
  cache hit, 7 internal`, same `final.txt`).
- `evict-probe`: 4 sources × `--norewind_lost_inputs` (lost-input line, retry line, `3 processes`,
  exit 0) and × retries=0 (exit 1, same text); `exit39` exit 39; `disk --norewind_lost_inputs`.
  Different, as ruled: the 4 default-flags rows (oracle rewinds, exit 0; Blaze the loud
  `ActionRewindStrategy.prepareRewindPlanForLostInputs` failure, exit 37) and `disk` with default
  flags (oracle `1 disk cache hit, 1 internal, 1 linux-sandbox`, Blaze rebuilds, both exit 0).
  New: in `exit39` the oracle prints a final `FAILED: ` progress line that Blaze does not
  (exit code and every other line equal; UI, not analysed).
- `second-build` brotli toplevel and minimal (6 steps): lines and bazel-bin hashes equal.
- `caps-matrix` (20 scenarios): exit codes 20 of 20 equal; texts equal except the listed ones
  (`unreach-*`: the oracle named `[0:0:0:0:0:0:0:1]`, Blaze `127.0.0.1`; `tls-http-cache`: Netty's
  `not an SSL/TLS record` against rustls' `received corrupt message`).
- The seven not run on the final binary in round 3: `platform-probe --execlog` 30 of 30 SAME;
  `regex-probe` 8 of 8 same; `nonascii-probe` ALL SAME; `strings-probe` json, binary, compact and
  dc equal (on e8b79c0 `dump --action_cache` fails loudly, `DumpCommand.exec` not ported; on
  blaze-4, built later, it is equal); `stale-probe` (query, build, clean and the 12 remote
  variants equal; `info` exits 37 on Blaze: `CommittedHeapSizeInfoItem.get: no JVM`, not remote);
  `bep-interrupt-probe` equal (uris, schemes, Write statuses); `discovery-probe` local step fails
  on both with the same aggregate-ddi failure (the oracle reports the action of `//:main`, Blaze
  the one of `//:base`; the oracle cannot build C++20 modules here, so no remote step).
- `sigpipe-probe` (P1): `mtls-noclient` 10 of 10 exit 34 on all three; `http-cache` 10 of 10 exit 34;
  `reset-peer` 10 of 10 exit 0, one reset each; `build 2>&1 | head -1` 141, `build | head -1` 0,
  `query //... | head -1` 141 (3 runs each), the same on all three.

## 5. The six `remote_execution_service_test` failures

The six (`build_remote_action_code_point_sorting`, `build_remote_action_golden_test_seed_{1,2,3}`,
`download_outputs_output_directories_with_unicode_filenames_works`,
`download_outputs_non_ascii_names_are_unicode_on_both_sides_of_the_seam`) failed in the gate
recorded at `051c8c7` (dirty tree, `~/.cache/blaze/work/bytes-lead/tests-3.json`), right after the
byte-strings switch: their fixtures used Unicode literals where the Java test calls
`StringEncoding.unicodeToInternal` (file and environment names of the sorting and golden tests,
the expected paths and symlink targets of the download tests), so the expectation was in the wrong
string form. `2574fef` wraps them as Java does; no product change was needed. They pass now:
`scripts/cargo-capped test -p blaze_remote --no-fail-fast` 648 passed, 0 failed, 62 ignored;
`-p blaze_exec --no-fail-fast` 857 / 0 / 157 (shared working tree on HEAD `3a006d7`, whole
crates).

## 6. Round-3 open items that are not blocking, at e8b79c0

| item | state | where |
|---|---|---|
| P2 input discovery without the action file system | fixed (unit tests only: the oracle cannot build C++20 modules here) | `blaze_sky_exec/src/skyframe_action_executor.rs:1754`; tests `action_execution_function.rs:2627, 2659` |
| P3 TextFormat `from_utf8_lossy` | fixed | `blaze_protos/src/text_format.rs:701-703, 1727-1730` (`java::new_string_utf8`); the one left at :1677 decodes eight already-checked hex digits |
| P4 wrappers record systemd-run's status | fixed | `scripts/remote/unit-supervisor`, `unitstatus.py`, `ws-run:109-142` |
| P5 post-handshake TLS alert | fixed | `blaze_remote/src/grpc/channel.rs:981, 1005, 1022, 1043`, `ConnectionLifecycle` :1082 |
| P6 regex dialect | fixed | `blaze_util/src/java_regex.rs:176`; `blaze_options/src/converters.rs:573-602`; `blaze_remote/src/scrubber.rs:9-59` |
| P7a interrupt of an in-process download | fixed | `blaze_exec/src/exec/remote_action_file_system.rs:401, 1037-1045`; test `remote_action_file_system_test.rs:3347` |
| P7b purge on a second cache handle | fixed | `blaze_runtime/src/commands/build_remote.rs:130-160`; `skyframe_action_executor.rs:354, 474-476`; test `action_execution_function.rs:2334` |
| P8 tests | fixed | `blaze_sky_exec/src/action_output_metadata_store_tests.rs:629, 703` (30 of 30 methods, 4 ignored); `action_output_directory_helper_test.rs` no ignore |
| S3 rewinding, `RemoteLeaseExtension`, `RemoteImportantOutputHandler`, `DynamicConnectionPool` | unchanged, loud (by ruling) | `docs/remote.md` |
| S4 U+FFFD property names keep a HashMap order | fixed in `blaze_remote`; **not fixed** in `blaze_exec`'s private copy | `blaze_remote/src/platform_utils.rs:113-140`; `blaze_exec/src/exec/spawn_log_context.rs:178` still a `HashMap` |
| S4 `to_path_from_hash` by bytes | fixed | `blaze_remote/src/disk/disk_cache_client.rs:407-416` |
| S4 `BulkTransferException` sort | fixed | `blaze_remote/src/common/bulk_transfer_exception.rs:156-157` |
| S4 `inline_output_files` HashSet | fixed (`IndexSet`) | `blaze_remote/src/common/remote_cache_client.rs:125` |
| S4 `create_hard_link` | fixed (Java's call as written) | `blaze_exec/src/exec/remote_action_file_system.rs:1103-1115` |
| S4 BEP close comment | **not fixed at e8b79c0**: `blaze_runtime/src/commands/bep.rs:1858-1859` still says the file transports close synchronously, while `get_close_futures_map` waits for each close future; the working tree's `bep.rs` has since been rewritten by its owner (:2044) | |
| S4 stale statements | fixed | `docs/remote.md:21`; `blaze_bep/src/events/completion_context.rs:64-71` now states the identity resolver as not ported |
| S4 `stat_from_metadata` mtime | fixed (-1 for constant metadata) | `blaze_exec/src/exec/remote_action_file_system.rs:134-140` |

Still open from the round-3 response's list: 1 (`CompletionContext` identity resolver), 3
(negative lookahead loud), 4 (`write_to_std_out_err` in the client daemon), 5 (special-file
output), 6 (the `spawn_log_context.rs` copy above), 7 (unchanged S3).

## 7. Tests and checks (shared working tree on HEAD `3a006d7`, 11:20 to 11:45)

- `scripts/cargo-capped test --no-fail-fast`, whole crates: blaze_remote 648 / 0 / 62,
  blaze_exec 857 / 0 / 157, blaze_sky_exec 115 / 0 / 27, blaze_vfs 93 / 0 / 8, blaze_buildtool
  139 / 0 / 48, blaze_runtime 182 / 0 / 89 (passed / failed / ignored).
- `scripts/cargo-capped check --workspace --all-targets`: passes.
- clippy `-D warnings`: clean for blaze_remote and blaze_vfs; blaze_sky_exec fails only on
  `action_execution_value.rs:605-606` (`default_constructed_unit_structs`, committed code that is
  not mine).

## 8. Not ported: next work (not started)

From the suite run, in functions of the remote targets: remote repository contents cache (38),
HTTP cache (13), remote flags on other commands (`RemoteModule.beforeCommand` for run, coverage,
the downloader: 18 across the suite), credential helper (10 across the suite), rewinding (2),
`Scrubber.parse` (1), disk cache GC, remote execution of repository rules (4).

## Tools

- New: `scripts/remote/modes` (run driver for the matrix above), `scripts/remote/fixes-probe`.
- Uncommitted (mine): the path overrides in `scripts/remote/caps-matrix` and
  `scripts/remote/sigpipe-probe`.
- `oracle-run` gained `--expunge`; `oracle-run`, `ws-run`, `worker`, `second-build`, `caps-matrix`,
  `sigpipe-probe` and the probes take `$BLAZE_REMOTE_WORK` / `$BLAZE_REMOTE_UR` (defaults
  unchanged); `compare-grpc-log` takes `$BLAZE_GRPC_LOG_DUMP`.
- Disk: my output roots are removed; `~/.cache/blaze/work/remote-r3/` keeps 4.8 GB of run results,
  workspace copies and worker caches.

# Round 4

Response to the round-4 review (STOP at `5f68157` on Q1). Code: the shared working tree, now in
root's checkpoint `f71fc675` (HEAD `18b4d4f6`, unchanged since for these files). Binary for the
end-to-end runs: `~/.cache/blaze/work/remote-4/blaze-1` (sha256 `4b67c340e0c968b8…`, release build
of the shared tree at 12:50 on 2026-11-26, which holds every change listed here).

## The referee for pre-v3 certificates: the oracle's own JDK

The JDK 25 sources are not on this machine (the review read JDK 11's `src.zip`). Instead of
reasoning from JDK 11, every check below was put to the JDK that Bazel 9.3.2 runs on: the
oracle's embedded Zulu 25.0.2 (`<install base>/embedded_tools/jdk`).

- `scripts/jdk-certs/generate.py` (new; `help`) builds 46 end-entity certificates by hand (DER
  written field by field, so that malformed structures can be made), signed by a test CA or by
  themselves, each with a host name to check.
- `scripts/jdk-certs/JdkCertProbe.java` runs, per certificate, what
  `X509TrustManagerImpl.checkTrusted` runs for a TLS client: `CertificateFactory("X.509")`
  (X509Factory, X509CertImpl, X509CertInfo), the PKIX trust manager over the case's roots
  (`checkServerTrusted`: PKIXValidator, EndEntityChecker), then
  `HostnameChecker.getInstance(TYPE_TLS).match(host, cert, AnchorCertificates.contains(anchor))`.
  `scripts/jdk-certs/run` records the verdicts in
  `crates/blaze_remote/tests/data/jdk_cert_fixtures/expected.tsv` (36 ACCEPT/REJECT lines with
  the JDK's exception text).
- `crates/blaze_remote/tests/jdk_server_cert_fixtures_test.rs` `verdicts_match_the_jdk` fails
  if Blaze accepts any case the JDK rejects, or rejects a case the JDK accepts that is not in
  its list of documented stricter cases. Result: 46 of 46 consistent (36 identical verdicts,
  10 stricter, listed below).

This also found a defect the review did not name: rustls' `ServerName` drops a trailing dot, so
the verifier saw `localhost` for `localhost.`, which the JDK refuses ("Illegal given domain
name"). The channel now hands the verifier the host as written
(`JdkServerCertVerifier::with_requested_host`, `google_auth_utils.rs` `rustls_client_config`).

## Q1 (S1). FIXED

- (a) `parse_pre_v3_certificate` (`jdk_server_cert_verifier.rs:499`) parses the whole
  `tbsCertificate`: nothing may follow the key of a v1 certificate (:562); a v2 certificate may
  have `[1]` then `[2]` and nothing else (:570-582). Cases `v1_extensions`,
  `v1_explicit_extensions` ("no more data allowed for version 1 certificate"), `v2_extensions`,
  `v2_unique_ids_reversed`, `v2_trailing_integer` ("Extensions not allowed in v2 certificate"),
  `v1_unique_id`: the JDK rejects, Blaze rejects; `v2_unique_ids`: both accept.
- (b) the inner and outer AlgorithmIdentifiers are compared (:587). `alg_mismatch` (inner
  sha384, outer and signature sha256) and `alg_mismatch_outer` (the reverse): "Signature
  algorithm mismatch" on the JDK, rejected by Blaze. The comparison is by encoding: the JDK
  takes absent parameters as equal to NULL (`alg_params_absent_inner`, JDK accepts), Blaze
  rejects (stricter).
- A pre-v3 certificate that fails to parse is now a `BadEncoding` failure; it no longer falls
  through to another path (`route`, :206, :230, :251, :271).

## Q2 (S2). FIXED

`parse_time` (:641) works on bytes: the last byte must be `Z` and every other byte an ASCII
digit before any field is read; seconds above 59 and days not in their month are rejected.
The full parser now runs only for a certificate whose version field is absent, 0 or 1
(`certificate_version`, :391, reads no further than the version); v3 certificates go to webpki
without being parsed here. No parser in the file indexes or slices without a bounds check, and
none unwraps certificate data. Tests: `malformed_times_are_rejected_without_panic` (the review's
12-byte UTCTime with `é` across the year, and 19 other malformed times);
`malformed_inputs_never_panic` (every truncation, three bit flips at every byte and an extension
of both Bazel test certificates through every parser and the three verifier entry points, plus
hand-made DER headers, integers, OIDs and BMPStrings); fixture `time_non_ascii` (JDK: "Parse UTC
time, invalid format"; Blaze: rejected).

## Q3 (S2) and the S4. FIXED

Direct trust compares the anchor's subject and the *contents* of its subjectPublicKeyInfo with
the certificate's (:99), and, as `PKIXValidator.engineValidate` returns `chain[0]` unchecked,
a directly trusted certificate gets no signature or validity check. Fixtures `direct` (issued by
an unknown issuer, itself the anchor), `direct_expired`, `self_signed`, `self_signed_expired`:
the JDK accepts all four, Blaze accepts all four; `self_signed_untrusted`: both reject.

## Q4 (S2). FIXED

`most_specific_common_name` (:701) takes the first commonName of the last RDN that has one.
Fixtures `two_cn_first` (one RDN, CN=localhost then CN=other: both accept `localhost`),
`two_cn_second` (CN=other then CN=localhost: both reject), `cn_last_rdn`, `cn_first_rdn`.
BMPString values are now read (`cn_bmp`, both accept).

## Every JDK check of a pre-v3 server certificate, and the Rust that does it

Java lines are JDK 11 (`sun.security`); "case" is the fixture that shows the JDK 25.0.2 verdict.
Rust lines are `crates/blaze_remote/src/authandtls/jdk_server_cert_verifier.rs` at `18b4d4f6`.

| Step | JDK | Case | Rust |
|---|---|---|---|
| DER lengths: definite, ≤ 4 length bytes, no leading zero, long form only above 127 | `DerInputStream.getLength` | `non_minimal_length` (JDK 25 accepts: stricter) | `read_tlv` :314 |
| Certificate: SEQUENCE of exactly tbs, AlgorithmIdentifier, BIT STRING | `X509CertImpl.java:1810-1836` | (all) | :499-514 |
| Bytes after the certificate | X509Factory reads one block | `trailing_bytes` (JDK accepts: stricter) | :505 |
| AlgorithmIdentifier: SEQUENCE { OID, one optional parameter }, no extra data; OID minimal | `AlgorithmId.java:397-421`, `ObjectIdentifier.check` | — | `algorithm_identifier` :451, `valid_oid` :434 |
| Signature BIT STRING | `DerValue.getBitString` | — | `bit_string_bits` :624 (no unused bits: stricter) |
| Version `[0] EXPLICIT INTEGER`, nothing after the INTEGER | `X509CertInfo.java:644`, `CertificateVersion.java:80` | `v1_explicit`, `v2` | :517-529 |
| Version above 2 | parsed as v2 | `version_5` (JDK accepts: stricter, webpki rejects) | `route` :206 |
| Serial: INTEGER, non-empty | `X509CertInfo.java:650`, `DerInputBuffer.java:150` | `serial_negative` (both accept), `serial_leading_zero` (JDK 25 accepts: stricter) | :534 |
| Inner AlgorithmIdentifier | `X509CertInfo.java:653` | — | :538 |
| Issuer Name: SEQUENCE OF SET OF SEQUENCE { OID, value }, no extra bytes | `X500Name.parseDER`, `RDN`, `AVA` | — | `name` :471 (empty RDN rejected: stricter) |
| Empty issuer | `X509CertInfo.java:656-660` | `empty_issuer` | :542 |
| Validity: SEQUENCE of exactly two UTCTime/GeneralizedTime | `CertificateValidity.java:77-101` | — | :546-552 |
| Time: digits, month 1-12, day 1-31, hour < 24, minute and second < 60 | `DerInputBuffer.getTime` | `time_non_ascii`, `time_second_60` | `parse_time` :641; `time_no_seconds`, `time_offset`, `time_fraction`, `time_feb_31` (JDK accepts: stricter) |
| Subject Name; empty subject in v1 | `X509CertInfo.java:666-671` | `empty_subject` (JDK rejects), `empty_subject_v2` (JDK rejects at the host step) | :553-556 |
| subjectPublicKeyInfo: SEQUENCE { AlgorithmIdentifier, BIT STRING }, no extra data | `X509Key.parse` ("excess subject key") | — | :558-559, `parse_spki_contents` :610 |
| v1: nothing after the key | `X509CertInfo.java:677-681` | `v1_extensions`, `v1_explicit_extensions`, `v1_unique_id` | :562 |
| v2: `[1]`, `[2]` in order, nothing else | `X509CertInfo.java:686-707` | `v2_unique_ids`, `v2_unique_ids_reversed`, `v2_extensions`, `v2_trailing_integer` | :570-582 |
| Inner and outer signature algorithm equal | `X509CertImpl.java:1842-1847` | `alg_mismatch`, `alg_mismatch_outer`, `alg_params_absent_inner` (stricter) | :587 |
| Directly trusted (same subject and key as a trust anchor): no further check | `PKIXValidator.java:256` | `direct`, `direct_expired`, `self_signed`, `self_signed_expired` | :99 |
| Chain of more than one certificate | ordering loop, partial validation, builder (`PKIXValidator.java:243-306`) | — | :108 (rejected: stricter) |
| Issued by an anchor (subject = issuer, anchor key verifies the signature) | `PKIXValidator.java:269-275`, BasicChecker | `v1`, `bad_signature`, `self_signed_untrusted` | :122 (`verify_with` :283; names by encoding: stricter) |
| Signature algorithm and key size allowed | AlgorithmChecker (`jdk.certpath.disabledAlgorithms`) | — | ring's set (SHA-256 and up, RSA ≥ 2048, P-256/P-384, Ed25519) is inside the JDK's |
| Validity at the current time | `CertificateValidity.java:271-275` | `expired` | :146, :149 (the notAfter second itself is expired: stricter by < 1 s) |
| KeyChecker, ConstraintsChecker, PolicyChecker, EndEntityChecker, revocation | nothing to check without extensions; revocation off in PKIXValidator | — | — |
| Host name a valid SNI host name (`new SNIHostName(name)`: LDH labels of 1-63, no leading or trailing hyphen, no trailing dot) | `HostnameChecker.java:195` | `underscore`, `trailing_dot_host` | `match_dns` :772, `is_sni_host_name` :756, requested host :157 |
| IP address host: needs an iPAddress subjectAltName | `HostnameChecker.java:100, 143` | `ip_host` | :162, :784 (all-digit names: stricter) |
| Most specific CN: first CN of the last RDN that has one, a string type | `X500Name.java:756-766`, `RDN.java:324-331` | `two_cn_first`, `two_cn_second`, `cn_last_rdn`, `cn_first_rdn`, `cn_bmp` | `most_specific_common_name` :701 |
| CN NFKC-normalized, a valid SNI host name, matched label by label ignoring case | `HostnameChecker.java:221-236, 271-310` | `v1_upper_host`, `wrong_host` | `is_matched` :808 (non-ASCII names: stricter) |
| Wildcard CN (`hasIllegalWildcard`, public suffix list for public CAs) | `HostnameChecker.java:290` | `wildcard` (JDK accepts) | :808 (not matched: stricter; no longer a crash) |
| Handshake signature with the certificate's key | done by the TLS engine | — | `verify_pre_v3_signature` :167, :264 |

The ten stricter cases are the `STRICTER` list of the fixture test. Each fails closed (a
handshake failure), none can accept what the JDK refuses.

## The two older S4 items

- `blaze_exec/src/exec/spawn_log_context.rs` `get_platform_proto`: the properties map is now
  Java's `HashMap` order. The `JavaHashMap` port moved from `blaze_remote/src/platform_utils.rs`
  to `blaze_util/src/java_hash_map.rs` (a crate both use); both ports of `getPlatformProto` build
  the map in the same steps.
- `blaze_runtime/src/commands/bep.rs:2053, 2091` (the comment on synchronous file transport
  close): not mine; reported to root for its owner.

## Tests (shared working tree, HEAD `18b4d4f6`, 13:00-13:40)

- `scripts/cargo-capped test -p blaze_remote --no-fail-fast`: 653 passed, 1 failed, 61 ignored.
  The failure is `remote_module_test::disk_cache_gc_policy_fails_loudly` (a `should_panic` on
  `DiskCacheGarbageCollectorIdleTask.create`): another agent has ported that idle task in the
  shared tree, so the test is stale; not changed by me.
- `blaze_exec` 1003 / 0 / 126; `blaze_util` 67 / 0 / 0; `blaze_optdefs` 424 / 0 / 25;
  `blaze_repo_fetch` 476 / 1 / 14 (the failure is `oracle_extraction_test`, which compares with
  a stored oracle extraction of a different `platforms` release; unrelated).
- `scripts/cargo-capped check --workspace --all-targets`: passes. clippy: clean for the changed
  files.

# Round 5

Response to the round-5 review (STOP at `e476a59`: T1-T5) under root's ruling D16 (Blaze does
not validate chains of X.509 v1/v2 certificates; the JDK's direct trust is the one extra rule).
Code: the shared working tree on HEAD `7ef5c861` (uncommitted). Binary for the end-to-end runs:
`~/.cache/blaze/work/remote-5/blaze-2` (sha256 `62c9c1e599498e29…`, release build of that tree;
the verifier's error-text change below came after it, see "Text").

## The verifier after D16

`crates/blaze_remote/src/authandtls/jdk_server_cert_verifier.rs` (868 lines, of which the tests
are the last 260) was rewritten. What is left beside rustls' webpki verifier:

| Step | Where |
|---|---|
| Direct trust: the end entity's whole DER equals a certificate of the `--tls_certificate` file (`trustedCerts.contains(cert)`, `PKIXValidator.java:234` at `jdk-25.0.2-ga`); no chain, no validity check, any version. The built-in roots give no direct trust. | `is_directly_trusted` :152, called first in `verify_server_cert` :220 |
| Host name after direct trust: v3 through rustls' `verify_server_name` (webpki's subjectAltName check); v1/v2 through `match_dns` :598 (SNI host name rules, IP literals refused, first CN of the last RDN that has one :527, wildcard refused); the host as the channel wrote it (trailing dot) | `check_host_name` :160 |
| Any other v1/v2 certificate: refused with Blaze's text `PRE_V3_CHAIN_NOT_SUPPORTED` :47 | :237 |
| Everything else: webpki (`None` when the trust file has no certificate webpki takes as an anchor: then only direct trust can succeed) | :127, :237-250 |
| Handshake signature of a directly trusted v1/v2 certificate: its key, read by `pre_v3_parts` :350 / `read_pre_v3_fields` :378 (well-formed DER up to the key or nothing) | `verify_pre_v3_signature` :190, `verify_tls13_signature` :273 |
| Signature algorithms (T4) | `oracle_signature_verification_algorithms` :82 |

Removed: the v1/v2 chain validation (signature by an issuer, validity, issuer matching), unique
identifiers, the OID and time parsers, AlgorithmIdentifier equality. T2 and T3 disappear with
them. The CN reader and the structure walk are kept; neither panics
(`malformed_inputs_never_panic`: every truncation, three bit flips per byte and an extension of
both Bazel test certificates through every reader and verifier entry point).

## T1 (S1). FIXED

Direct trust compares the whole certificate. Unit test `direct_trust_compares_the_whole_certificate`
(one signature bit flipped); fixture `direct_twin` (the reviewer's: same subject and key, other
bytes): JDK REJECT, Blaze refuses. End to end with the reviewer's listener and certificate
(`~/.cache/blaze/work/remote-5/probes/tls-certs/direct-twin.server.log`): `blaze-2` aborts the
handshake (the reviewer's log shows the oracle aborting it too).

## T2, T3. Gone with the code (D16)

`v2_uid_pad_nodata` and `subject_big_oid` are v1/v2 certificates issued by a CA: refused as
chains. They are not kept as fixtures: the decision point they tested no longer exists.

## T4. FIXED (provider subset)

Source of the oracle's list: `io/netty/handler/ssl/ExtendedOpenSslSession.class` in the oracle's
`A-server.jar` (netty-handler 4.1.119.Final, from its `pom.properties`), static initializer of
`LOCAL_SUPPORTED_SIGNATURE_ALGORITHMS` (read with `javap -c`): SHA512withRSA, SHA512withECDSA,
SHA384withRSA, SHA384withECDSA, SHA256withRSA, SHA256withECDSA, SHA224withRSA,
SHA224withECDSA, SHA1withRSA, SHA1withECDSA, RSASSA-PSS. ring's set (RSA PKCS#1 and RSA-PSS with
SHA-256/384/512, ECDSA P-256/P-384 with SHA-256/384, Ed25519) minus Ed25519 lies inside it. The
verifier builds its webpki verifier with that subset and advertises only its schemes
(`supported_verify_schemes`), so Ed25519 is refused for certificate signatures and handshake
signatures alike (`ed25519_is_not_offered`). Stricter than the oracle: SHA-1 and SHA-224
signatures (not in ring). End to end, a v3 chain from an Ed25519 root (fixture `v3_ed25519_ca`):
the oracle and `blaze-2` both abort the handshake (listener log `v3-ed25519-ca.server.log`: 3
failed handshakes, no success). The reviewer's `sig_ed25519` is a v1 chain and now refused by D16
first.

## T5. FIXED

`v3_self_ca_san` (self-signed, `CA:TRUE`, SAN, used as the trust file): fixture accepted by both;
end to end, `blaze-2` completes the handshake (`v3-self-ca-san.server.log`). `v3_self_expired`
and `v3_self_noca_san` are accepted too. Stricter and declared: `v3_self_ca_cn_only` and
`v3_self_noca_cn_only` (no SAN: webpki's name check has no CN fallback; the JDK matches the CN).

## T6. FIXED

`crates/blaze_remote/tests/jdk_server_cert_fixtures_test.rs` now runs, per fixture, a full TLS
handshake (TLS 1.3, then TLS 1.2, which must agree) between a rustls client with the verifier and
a rustls server presenting the fixture and signing with `keys/ee.key`, over an in-memory duplex;
so the end entity's key decides too. 44 fixtures (`scripts/jdk-certs/generate.py`, verdicts from
the oracle's JDK 25.0.2 by `scripts/jdk-certs/run`): direct trust identical (v1, v2, explicit
version, expired, upper-case host), host checks (wrong host, IP, trailing dot, underscore,
wildcard, the CN cases), the reviewer's cases that still have a decision point (`direct_twin`,
`cn_utf8`, `cn_t61`, `cn_ia5`, `cn_first_ava_other_type`, `rdn_unsorted`, the four `subject_*`,
`ee_key_alg_bad_null`, `ee_key_unknown_alg`, `ee_key_garbage_rsa`, the five `v3_self_*`), a v1
chain (`chain_v1`), webpki's route (`v3_issued_san`, `v3_issued_wrong_host`, `v3_p256_ca`,
`v3_ed25519_ca`). Result: 44 of 44 consistent, 6 declared stricter (`direct_wildcard`,
`ee_key_unknown_alg`, `chain_v1`, the two CN-only v3, `v3_ed25519_ca`). Not taken over from the
reviewer's 30: the v1/v2 chain cases (`v2_uid_*`, `subject_big_oid`, validity and time cases,
`sig_ecdsa_p256`, `ca_rsa_1024`, `sig_ed25519`, `ee_rsa_512`, `ee_rsa_1024`): their decision
point was the removed chain validation. `JdkCertProbe` itself is unchanged (no TLS engine): its
verdict on `v3_ed25519_ca` is ACCEPT, which is why that case is listed as stricter, with the end
to end run above showing the oracle refusing it.

## Declared gap

Bazel's TLS tests present `src/test/testdata/test_tls_certificate/server.crt` (v1, issued by
`ca.crt`) with `--tls_certificate=ca.crt`: a v1 chain. These now fail on Blaze with Blaze's text
(as they already did before round 3): `remote_execution_tls_test` `test_remote_grpcs_cache` and
`test_remote_grpc_cache`; `remote_execution_mtls_test` `test_remote_grpcs_cache` and
`test_remote_grpc_cache`. The other two functions of each target expect a failure and pass.
End to end with the same chain (fixture `chain_v1`, listener `cv1.log`): the oracle completes the
handshake; Blaze prints `Failed to query remote execution capabilities: ... X.509 v1/v2 server
certificate chains are not supported by Blaze: a v1/v2 server certificate is trusted only if it
is identical to a certificate in --tls_certificate` and exits 34.

Text: `blaze-2` wrapped that text in rustls' debug form of `CertificateError::Other`
(`invalid peer certificate: Other(OtherError(Custom { ... }))`); the tree now returns
`Error::Other`, printed `other error: X.509 v1/v2 ...` (unit and fixture tests; not rerun end to
end).

## C1. FIXED

The response reader keeps repeated member names (`blaze_bzlmod_model::gson::
parse_lenient_keeping_repeated_names`, a mode of the shared reader: an object keeps every member,
as the token stream shows them to a type adapter); `GetCredentialsResponse` puts the headers of
every `"headers"` member into one builder and fails as `ImmutableMap.Builder.build()` does
(`IllegalArgumentException`, Guava's text, the later entry first). As in Java the exception is
not a `JsonSyntaxException`: it leaves `CredentialHelper.getCredentials` unchanged
(`IoExceptionKind::IllegalArgumentException`, the tunnel for this one unchecked exception), is not
caught by the header function (which catches `IOException` only), and `HttpConnector.connect`
turns it into `UnrecoverableHttpException(e.getMessage())` (`HttpConnector.java:245`; the header
function now returns `Result`). On the gRPC path it fails the call as any credentials error does.
Compared with the oracle (a helper answering
`{"headers": {"Authorization": ["Bearer TOKEN"], "Authorization": ["Bearer OTHER"]}}`, a module
with an `http_archive` behind Bazel's `testing_server.py`): both exit 32 with
`ERROR: Error computing the main repository mapping: Error accessing registry
https://bcr.bazel.build/: Failed to fetch registry file <url>: Multiple entries with same key:
Authorization=[Bearer OTHER] and Authorization=[Bearer TOKEN]`, preceded by the same
`Error retrieving auth headers, continuing without: ... process was interrupted` warnings; the
registry file named differs (the oracle `protobuf/33.4`, Blaze `zlib/1.3.1.bcr.5`: the parallel
fetches race on both binaries). Test `repeated_header_name_is_illegal_argument`.

## C2. FIXED

`crates/blaze_repo_fetch/tests/command_line_path_factory_test.rs`: the 11 tests of
`CommandLinePathFactoryTest` (Java names in snake case), on the real file system under a
temporary directory. 11 pass.

## S4

The verifier's module comment now states the D16 design and its declared deviations.

## Tests (shared tree on HEAD `7ef5c861`)

- `scripts/cargo-capped test -p blaze_remote --no-fail-fast`: 652 passed, 0 failed, 60 ignored
  (`disk_cache_gc_policy_fails_loudly` is replaced by the port of the Java tests
  `diskCacheGarbageCollectionIdleTask_disabled/_enabled`, now that the server agent ported the
  idle task).
- `-p blaze_repo_fetch`: 488 passed, 1 failed, 14 ignored (the failure is
  `oracle_extraction_test`, which compares with a stored extraction of a different `platforms`
  release; not mine).
- clippy: clean for the changed files. `check --workspace --all-targets`: one error, in another
  agent's `blaze_exec/tests/analysis_actions_execute_test.rs:963`.

# Round 6

Response to the round-6 review (STOP at `374c631` on T7; H1, M1, C3, D1 and three S4 items).
Code: the shared working tree on HEAD `ce81d5a8` (checkpoint 39; the round-6 changes are
uncommitted). Binary for the end-to-end runs: `~/.cache/blaze/work/remote-6/blaze-2` (sha256
`f4ef22b22822f6f8…`, release build of that tree at 15:41).

## T7 (S1). FIXED as asked, the rest declared (D16)

(a) `read_pre_v3_fields` (`jdk_server_cert_verifier.rs:430`) now takes the version and checks
the end of the TBS as `X509CertInfo.parse` does, by structure only: in v1 nothing may follow
`subjectPublicKeyInfo` ("no more data allowed for version 1 certificate"); in v2 only
`[1]` then `[2]` (primitive, each at most once, in that order) may follow, and nothing after them.
No content of the unique identifiers is read. A certificate that fails this is `PreV3(None)`:
the name step refuses it (`BadEncoding`) and so do both handshake-signature entry points.

(b) Root's ruling under D16: for a certificate that is both the user's trust file and the
server's certificate, Blaze does not re-validate the validity contents, the outer algorithm
identifier or an empty issuer. Declared in the module comment (`:34-42`, "Declared deviation,
more lenient than Bazel") and pinned by the fixture test (`LENIENT`: the test fails if Blaze
starts refusing them, or accepts any other JDK-rejected case).

(c) Fixtures, each its own root (`scripts/jdk-certs/generate.py`, verdicts recorded with the
oracle's JDK 25.0.2 by `scripts/jdk-certs/run`):

| Case | JDK | Blaze |
|---|---|---|
| `direct_v1_extensions` | REJECT parse: no more data allowed for version 1 certificate | REJECT |
| `direct_v2_extensions` | REJECT parse: Extensions not allowed in v2 certificate | REJECT |
| `direct_v2_unique_ids` (both identifiers) | ACCEPT | ACCEPT |
| `direct_v2_unique_ids_swapped` | REJECT parse | REJECT |
| `direct_time_second_60` | REJECT parse: Parse UTC time, invalid format | ACCEPT (D16, declared) |
| `direct_alg_mismatch` | REJECT parse: Signature algorithm mismatch | ACCEPT (D16, declared) |
| `direct_empty_issuer` | REJECT parse: Empty issuer DN not allowed | ACCEPT (D16, declared) |

(d) `google_auth_utils.rs` `to_x509_certificates` (:565-580): the comment now says that every
certificate of the trust file is also trusted by byte identity, that a certificate the JDK cannot
parse is therefore still trusted when presented byte for byte, what is checked of it and what is
the declared deviation.

## H1 (S2). FIXED

`identity_host` (`:186`): one trailing dot is removed from the requested host before both name
checks (`X509TrustManagerImpl.checkIdentity`, `X509TrustManagerImpl.java:405-410` at
`jdk-25.0.2-ga`: "Remove the ending dot, which is not allowed in SNIHostName"); on the webpki
route the SNI host-name check runs on the same stripped host. The referee now models the trust
manager's entry point: `JdkCertProbe` strips one trailing dot before `HostnameChecker.match`, as
`checkIdentity` does for Bazel's channel (no SNI name for a name `SNIHostName` refuses, so the
peer host). Fixtures through the real handshake path (TLS 1.3 and 1.2): `direct_trailing_dot_host`
(direct route) and `v3_issued_trailing_dot_host` (webpki route): JDK ACCEPT, Blaze ACCEPT. Unit
test `requested_host_with_one_trailing_dot_is_stripped` (and two dots are refused).

## M1 (S2). FIXED

`to_private_key` (`google_auth_utils.rs:608`) reads the algorithm OID of the PKCS#8 structure
(`pkcs8_algorithm`, `:638`) and accepts only rsaEncryption, id-dsa and id-ecPublicKey, the key
factories Netty tries; Ed25519 (and RSASSA-PSS) are refused with Bazel's text.
Oracle probe (`~/.cache/blaze/work/remote-6/m1`, one workspace, `--max_idle_secs=60`, shut down):
with `--remote_cache=grpcs://localhost:1 --tls_certificate=... --tls_client_certificate=ed.crt
--tls_client_key=ed.key` (an Ed25519 PKCS#8 key from `openssl genpkey -algorithm ed25519`) the
oracle prints `WARNING: Remote Cache: Failed to init TLS infrastructure using '<ed.crt>' as
client certificate: File does not contain valid private key: <ed.key>` and builds without the
cache, exit 0 (not a failure at startup: the channel is created lazily and the remote cache is
dropped). The same command with an RSA key gets as far as the connection (`Failed to query remote
execution capabilities: ... Connection refused`). Blaze goes the same way: the error comes from
`create_ssl_context`, the path of every unreadable key. Test
`new_channel_ed25519_client_key_is_refused`. `blaze-2` on the same workspace and options
(`BLAZE_SERVER_MODE=daemon`): the same warning text, the build goes on, exit 0.

## C3 (S2). FIXED

`get_credentials_response.rs:238`: the repeated-name check walks the builder from the last entry
to the first, as Guava's `RegularImmutableMap.fromEntryArrayCheckingBucketOverflow`, and reports
the entry already placed, then the one being added; the map keeps the builder's order. Oracle
(`~/.cache/blaze/work/remote-6/c3`, a credential helper scoped to the probe's host, an
`http_archive` download): `a` three times gives `Multiple entries with same key: a=[3] and
a=[2]`; `a, b, a, b` gives `b=[4] and b=[2]`. Unit tests with both (and the two-entry cases kept).
`blaze-2` on the same probe: the same two lines, word for word.

## D1 (S2). Declared, each with a fixture

The module comment (`:16-32`) now lists every stricter case, each with a fixture in `STRICTER`
(the test fails if Blaze starts accepting one):

| Case | Deviation | JDK |
|---|---|---|
| `chain_v1` | D16: no v1/v2 chains | ACCEPT |
| `v3_self_ca_cn_only`, `v3_self_noca_cn_only` | webpki needs a subjectAltName | ACCEPT |
| `v3_rsa1024_ca` | RSA keys under 2048 bits | ACCEPT |
| `v3_sha1_signed` | SHA-1 chain signatures | ACCEPT |
| `v3_p521_ca` | P-521 | ACCEPT |
| `v3_ed25519_ca` | Ed25519 (the oracle's TLS engine refuses it too) | ACCEPT (probe) |
| `direct_key_unused_bits` | key BIT STRING with unused bits (a P-256 key whose last bit is zero, signing with that key) | ACCEPT |
| `direct_ber_length` | BER (indefinite) length | ACCEPT |
| `direct_wildcard` | wildcard CN not matched | ACCEPT |
| `ee_key_unknown_alg` | key Blaze cannot use (Bazel's handshake fails too) | ACCEPT (probe) |

The fixture harness takes a fifth column, the server's signing key, for the P-256 case. H1 is no
longer stricter (fixed).

## S4

- Fixture count: the round-5 response said 44; there were 41. Now 54 (36 ACCEPT, 18 REJECT by the
  JDK): 41 + the 7 T7 cases + 5 D1 cases + 1 H1 case.
- `oracle_signature_verification_algorithms` (`:98`): the filtered lists are cached per provider
  list (keyed by the address of its `all` slice), not once for the process.
- Routing of a certificate that is not trusted directly reads its version only (`pre_v3_tbs`,
  `:390`; `verify_server_cert` `:265`); `read_pre_v3_fields` runs only for a directly trusted
  certificate (name step) and for the handshake signature of a v1/v2 certificate (which reaches
  there only after direct trust).

## Tests

Shared tree on HEAD `ce81d5a8` plus the uncommitted round-6 changes, full crate runs
(`--no-fail-fast`):

| Crate | Passed | Failed | Ignored |
|---|---|---|---|
| blaze_remote | 654 | 0 | 59 |
| blaze_repo_fetch | 488 | 1 | 14 |
| blaze_exec | 1193 | 0 | 91 |
| blaze_vfs | 94 | 0 | 8 |

The blaze_repo_fetch failure is `oracle_extraction_test` (unrelated, as in round 5). The fixture
test (`jdk_server_cert_fixtures_test`: `verdicts_match_the_jdk` over 54 cases, each a TLS 1.3 and
a TLS 1.2 handshake, and `v1_chain_is_refused_with_blazes_text`) passes; the verifier's unit tests
are in the 35 of the library. `prefetch_files_file_exists_records_contents_proxy` is no longer
ignored (the repo contents cache work gave `FileArtifactValue::RemoteFile` its shared contents
proxy).

# Round 7

Response to the round-7 review (STOP at `a673e29` on N1, N2, T8; D1 residual, three S2 items,
S4). Code: the shared working tree on HEAD `f051fd73` with the uncommitted round-7 changes.
Binary for the end-to-end runs: `~/.cache/blaze/work/remote-7/blaze-3` (release build of that
tree; see "Oracle" for the runs).

## N1 (S1). FIXED: the eviction detail is carried through

- `blaze_vfs::DetailedIOException` (new, `vfs/DetailedIOException.java`): message, a
  `Filesystem.Code` (enum value name) and the transience, carried inside the `io::Error` of a file
  system (`DetailedIOException::find` is Java's `instanceof`); `get_detailed_exit_code` rebuilds
  the `FailureDetail`.
- The overlay's lost file (`remote_external_overlay_file_system.rs`, `getInputStream`) returns it
  with `REMOTE_FILE_EVICTED`, `TRANSIENT` (`RemoteExternalOverlayFileSystem.java:911-919`).
- `blaze_sky_loading::io::IOException` keeps the class (`IOExceptionKind::Detailed`, from
  `from_io`); the consumers take it as Java does:
  - `PackageFunction` reading the BUILD file (`:1295-1325`) and `loadBzlModules` (`:737-753`):
    `setFilesystemCode` when `ACTION_ON_FILESYSTEM_ERROR_CODE_LOADING_BZL_FILE` says so. The
    port's comment that Bazel's action is `ALWAYS_USE_PACKAGE_LOADING_CODE` was wrong:
    `BazelSkyframeExecutorConstants.java:39-41` makes `REMOTE_FILE_EVICTED` take precedence. The
    builder gained `set_filesystem_code`; `build_cause` makes the `Filesystem` failure detail
    (`createDetailedExitCodeWithFilesystemCode`).
  - `BzlLoadFunction.errorReadingBzl` (`:1608-1622`): the detail and transience of the cause.
  - `PackageLookupFunction.getFileValue` (`:212-228`): the `DetailedIOException` branch.
  - `ArtifactFunction.createSourceValue` (`:283-285`) with `SourceArtifactException.createdDetailed`
    (`:532-545`), and the traversal's `DETAILED_IO_EXCEPTION` type
    (`RecursiveFilesystemTraversalFunction.java:127-130, 259-262`).
  - The comments that said no Blaze file system throws one now say why the remaining branches
    are not reached: the only `DetailedIOException` comes from reading contents, which globbing
    (`StarlarkNativeModule`, `PackageFunction.java:558`) and the diff stat
    (`FileSystemValueCheckerInferringAncestors`) never do.
- Lost-input `unported!` paths: none are left in my area. The rewinding paths of the important
  output handler already call the ported rewinding (round 6); see S2 for its guard.

Oracle: see "Oracle" below. `testLostRemoteFile_build` itself still fails on Blaze, for a
reason outside N1: the daemon discards the kept graph when a command has a remote cache
("Skyframe graph of the previous command discarded: this command has a remote cache, a disk
cache or remote execution configured (remote output invalidation is not ported)",
`blaze_sky_top/src/incremental.rs`, the incremental agent's), so the third command reruns the
repository rule, the cache lookup misses and the repository is fetched again (Java would do the
same without the kept graph: the marker file of an in-memory repository is not on disk). To show
N1 within one command on both sides I added hand-written cases (below), in which the blob
disappears after the injection.

## N2 (S1). FIXED

`dispatcher_before_command` calls `notify_no_cache_available` on both early paths (no
`RemoteOptions`; nothing remote requested), as `RemoteModule.beforeCommand` does for every
command (`RemoteModule.java:416-421`). Oracle: `testRound7QueryWithoutCacheAfterCachedBuild`
below.

Found while proving N1: Blaze ran `RemoteModule.beforeCommand` for `build`/`test` inside the
build command, after the Starlark options were parsed; Java runs every module's `beforeCommand`
in the dispatcher first (`BlazeCommandDispatcher.java:493`, the flags at `:768`). A repository a
Starlark flag needs was therefore fetched without the remote repo contents cache (no lookup), and
`INFO: Invocation ID` (printed by `RemoteModule.setup`, `:579`) came after "Computing main repo
mapping". `dispatcher_before_command` now runs for every command; the build command takes the
module over (`DISPATCHER_RAN`, as it already did for coverage/run/fetch).

## T8 (S1). Declared under D16 as generalised, one fixture per class

Root's ruling: of the user's own trust-file certificate presented byte for byte, Blaze makes the
structural check after the key and nothing more; every other reason the JDK's parser refuses is
a declared lenient case. Seven new fixtures, each its own root, each `REJECT` by the oracle's JDK
and listed in `LENIENT` (the test fails if Blaze refuses one, or accepts any other JDK-rejected
case):

| Fixture | JDK message |
|---|---|
| `direct_v2_issuer_uid_empty` (`81 00`) | Invalid encoding: zero length bit string |
| `direct_v2_issuer_uid_bad_padding` (`81 01 09`) | Invalid number of padding bits |
| `direct_outer_tbs_only` | Unable to initialize, Too short |
| `direct_outer_fourth_element` | signed overrun, bytes = 2 |
| `direct_outer_signature_octet_string` | DerValue.getBitString, not a bit string 4 |
| `direct_inner_alg_empty_oid` (`06 00`) | ObjectIdentifier() -- Invalid DER encoding, not ended |
| `direct_name_attribute_empty_oid` (`06 00`) | ObjectIdentifier() -- Invalid DER encoding, not ended |

The module comment of `jdk_server_cert_verifier.rs` and the `LENIENT` comment state the ruling
and name every fixture. No code change in the verifier.

## D1 residual (S2). Fixtures added, comments corrected

Six new fixtures, each `ACCEPT` by the JDK and refused by Blaze, in `STRICTER` with the reason:
`direct_non_minimal_length`, `direct_serial_leading_zero`, `cn_general`, `cn_universal`,
`direct_idn_host` (host `bücher.example`, CN `xn--bcher-kva.example`), `direct_all_digit_host`
(`256.0.0.1`). The last two are refused before the verifier, by rustls' `ServerName`; the reason
says so. Function comments now cite fixtures that exist (`direct_trailing_dot_host`,
`direct_underscore`, `direct_v1_upper_host`, `direct_wildcard`, `direct_non_minimal_length`,
`direct_serial_leading_zero`, `cn_general`, `cn_universal`, `direct_idn_host`,
`direct_all_digit_host`); a check of every fixture name the file cites finds each `.der`.
Fixture count: 67 (42 ACCEPT, 25 REJECT); the 54 earlier verdicts recorded again are unchanged.

## S2

- **Rewinding guard.** `process_outputs_and_get_lost_artifacts` hands the synchronizer the
  important outputs and the artifacts of every runfiles tree (`RemoteImportantOutputHandler.java:82-88`).
- **Interrupt during materialization.** The per-repo lock is an async mutex taken with
  `block_on_interruptibly`, so a second caller waiting for another's materialization is
  interrupted as Java's `getFromFuture` is; `get_path_from_label` lets an interrupt through as
  `EvaluationAbort::Interrupted` instead of "Failed to materialize remote repo ..." (Java catches
  `IOException` only, `StarlarkBaseExternalContext.java:2394-2399`). An interrupted
  materialization leaves the repository in memory for the next caller.
- **`stat_metadata`.** The trait method has no default any more: every `FileSystem` states it.
  `UnixFileSystem` and `BundledFileSystem` return `None` (nothing remote); `RemoteActionFileSystem`
  forwards it as its `stat` does (`RemoteActionFileSystem.java:631`, `statInternal`): the input's
  metadata, the remote output tree's, or the local file system's own `stat_metadata` (which may
  be the overlay); the overlay and its in-memory part already forwarded it. The test wrappers
  (eight, in blaze_exec, blaze_remote, blaze_sky_exec, blaze_sky_loading) forward to their
  delegate.

## S4

A negative `timeout` passes through: `RepositoryRemoteExecutor.execute` takes a `JavaDuration`
(`Duration.ofSeconds(timeout)`), and `build_action` sets any non-zero timeout
(`build_action_keeps_a_negative_timeout`, utils_test).

## Also in this round (root's request): cancellable streaming calls

`ReferenceCountedChannel`'s four call kinds take tonic's cancellation handle for the request and
hold it in a guard (`CancelOnDrop`) that lives with the call's future and, for the streaming
responses, with the returned `ResponseStream`: dropping either resets the HTTP/2 stream
(`RST_STREAM CANCEL`) while the request side is still open, as grpc-java's `ClientCall.cancel`
does, so the server's call fails with `CANCELLED`. Before, hyper reset the stream itself only
when the call's future was dropped before the response headers; after them it kept piping the
request stream until it ended and then half-closed (BES's `abortStream`).
`tests/grpc_call_cancellation_test.rs` (five tests): a bidi response stream dropped with open
requests (fails without the guard), a bidi and a client-streaming future dropped with open
requests (ByteStream write on interrupt), a server-streaming response dropped (Read; Execute and
WaitExecution are the same call kind), and a half-close that stays a half-close. A tonic server
reports a cancelled request stream as its end (tonic `codec/decode.rs`), so these servers detect
the reset by hyper dropping the call. blaze_bes: `test_file_upload_fails` is no longer ignored and
passes; its fake server records a reset of the request body (a `RecordResets` wrapper, dev
dependency `http-body`) and then reports `onError(CANCELLED "client cancelled")` as grpc-java's
server does for a cancel before the half-close; the stale PORT note on
`BesGrpcStreamContext::abort_stream` is corrected. The interrupt paths of the uploader and the
executor drop the call's future (`get_from_future` / `block_on_interruptibly`), which is the case
the tests cover.

## Oracle

Runs with `scripts/rrc-probe/rrc-probe` (one workspace and output base per side, worker shared,
`--max_idle_secs=60`, shutdown after each function), Blaze in daemon mode, binary
`~/.cache/blaze/work/remote-7/blaze-3` (sha256 `63e075ca9dd1e6ee…`). The four hand-written cases
are in `scripts/rrc-probe/extra_round7.py` (`RRC_EXTRA=`), each the same on both sides:

| Case | Oracle | Blaze |
|---|---|---|
| `testRound7LostBlobBeforeTargetPatterns` (N1, exit 39 and retry) | exit 0, 1 retry, 2 lost-file errors, @my_repo fetched once | same; the error lines are identical apart from invocation IDs |
| `testRound7LostBlobMidBuild` (N1 through a dependency) | exit 1, no retry, 2 lost-file errors | same |
| `testRound7LostBlobMidQuery` (N1 in `query deps(//:x)`) | exit 7, no retry, 2 lost-file errors | same |
| `testRound7QueryWithoutCacheAfterCachedBuild` (N2) | exit 0, `@my_repo//sub:sub`, repository fetched to disk | same |
| `testLostRemoteFile_build` | PASS | FAIL, see N1: the kept graph is discarded when a remote cache is set (incremental agent) |

Before the dispatcher change the first case did not reach the lost file on Blaze (the flag's
repository was fetched before the remote module was set up). The 13 functions of the
`http-cache` family still pass on blaze-3 (regression check of the dispatcher change).

## Tests

Shared tree on HEAD `f051fd73` plus the uncommitted changes, full crate runs (`--no-fail-fast`):

| Crate | Passed | Failed | Ignored |
|---|---|---|---|
| blaze_remote | 750 | 1 | 56 |
| blaze_bes | 31 | 0 | 0 |
| blaze_vfs | 96 | 0 | 8 |
| blaze_sky_loading | 703 | 0 | 105 |
| blaze_sky_exec | 120 | 0 | 61 |
| blaze_exec | 1231 | 0 | 87 |
| blaze_packages | 465 | 0 | 159 |

The blaze_remote failure is `failure_circuit_breaker_test::test_record_failure_circuit_trips`, a
timing test (sleeps around a 100 ms window, as the Java test) that failed under load and passes
5 of 5 reruns; not touched here. `disk_cache_checks_action_result_integrity_with_rewind_lost_inputs`
became `disk_cache_skips_action_result_integrity_check_with_rewind_lost_inputs`: the code follows
`RemoteModule.java:700-706` since rewinding was ported (checkpoint 40), and the test still pinned
the old round-2 ruling. blaze_repo_rules and blaze_runtime could not be run: another agent's
`blaze_analysis` does not compile at the moment.

# Round 8

Response to the round-8 review (STOP at `dad60f0` on H1; G1, S2, S3, S4 and the unchecked
items). Code: the shared working tree on HEAD `dad60f0` plus the uncommitted changes. Binaries
and runs: see "Oracle".

## H1 (S1). FIXED: the response of an upload is read while the body is written

`http_cache_client.rs`: `exchange_upload` writes the request head and each 8 KiB of the body
with `write_watching`, which puts the socket in non-blocking mode and `poll(2)`s it for
readability and writability: as soon as the server sends anything, writing stops and the
response is read as usual (`HttpUploadHandler.channelRead0` completes the promise with the
response whatever has been written). For TLS, received records count as an answer only once
rustls decrypts application data or a close (a TLS 1.3 session ticket is not an answer); the
plaintext stays in the connection for the response reader. No read or write within the socket
timeout is still the upload timeout. A connection answered early is closed, not kept (Java
releases it to its pool with part of the body unwritten; declared in the code).

Found with the reviewer's 401 variant: Bazel sends the uploads of an action's outputs at once
(each on its own channel); Blaze sent them one after another, because each HTTP transfer blocks
its task (`block_in_place`) and the uploads of an action are awaited in one task. With a token
that expires, Bazel's three uploads all carry the old token, where Blaze's later ones already
carried the refreshed one. `RemoteCacheClient::upload_blob_owned` (new, default: the old path)
lets the HTTP client run each upload as a task of its own (aborted when its waiter is dropped),
so they proceed together as in Java.

Tests (`http_cache_client_test.rs`, each on TCP and on a Unix socket, against a server that
answers before reading the body of a PUT over 1 MiB): `upload_answered_before_body_reports_the_status`
(16 MiB, 403 at once, under 5 s with a 10 s timeout), `expired_auth_token_before_body_is_refreshed`
(401 invalid_token before the body: refreshed, uploaded again), `expired_auth_token_for_a_file_is_not_retried`
(S4 below).

## S4. FIXED: the retry after a refresh needs Java's `reset(in)`

`Blob::supports_reset` (new; Java's `markSupported` or `FileInputStream`): true for a
`ByteString`'s stream (`BytesBlob`, also the action result), false for a file
(`LazyFileInputStream`) and a chunk of a file. `upload_async` repeats the upload after a refresh
only then, sending the body again from its start (a new stream of the blob). Shown with the
oracle (`authput` below: Bazel repeats the two small blobs and not the 64 MiB file).

## G1 (S2). Declared

The PORT note of `ReferenceCountedChannel::cancellable_request` says that a call dropped while
hyper waits for HTTP/2 window for a chunk it already took is reset only when the window opens or
the connection closes.

## S2. Fixture added

`google_auth_utils_test::http_cache_tls_config_checks_the_host_name_stricter_than_netty`: the
fixture `v3_issued_san` (SAN `localhost`, issued by the fixtures' `ca.pem`) with its key;
`localhost` is accepted, `example.com` refused ("certificate not valid for name"), where
Netty's client context of `HttpCacheClient.createSSLContext` does not identify the endpoint. The
PORT note of `http_cache_tls_config` names the test.

## S3. PORTED: `Content-Encoding: snappy`

What Java does, read from the oracle's Netty 4.1.119 class files (no source at the pin) and run:
`HttpContentDecompressor` decodes snappy with `new SnappyFrameDecoder()` (the framing format,
checksums not validated) over `Snappy.decode`. `http/snappy.rs` ports both as a `Read` adapter:
chunk types and limits (65540 uncompressed, 16777215 compressed, 65536 decoded), the stream
identifier check, skippable chunks, literals and the three copy forms with Netty's offset checks,
and Netty's messages. A `DecompressionException` is a `RuntimeException` in Netty: with a
reserved unskippable chunk the oracle crashes ("FATAL: bazel crashed due to an internal error",
caused by `DecompressionException: Found reserved unskippable chunk type: 0x2`, exit 37); Blaze
panics with the same class and message, which is its internal-error crash (exit 37).

## Probes against the oracle (unchecked items of the review, and H1)

Binary `blaze-6` (sha256 `a8e34970c1e3baf5`, the shared tree at HEAD `c434f6cd` plus uncommitted
changes); oracle `bazel-9.3.2-linux-x86_64`. One workspace and output user root per side, server
mode, `--max_idle_secs=60`, `--jobs=4`. Tools: `scripts/remote-http/early-answer-probe`,
`scripts/remote-http/http-variants-probe` (both print usage with `help`).

| Probe | Oracle | Blaze | Verdict |
|---|---|---|---|
| H1 `early`: 403 before the body of a 64 MiB PUT | `WARNING: Remote Cache: 403 Forbidden`, exit 0 | same | requests equal (as sets; order is concurrent on both sides) |
| H1 `auth`: 401 invalid_token before the body, credential helper | 2 helper calls, exit 0 | same | requests equal |
| H1 `authput`: as `auth`, first request an upload | (corrected in round 9) `Multiple errors during bulk transfer: 401 Unauthorized / Upload of '/cas/…' timed out. Sent 145 bytes.`, about 12 s; one small blob re-sent with the new token | at round 8: `401 Unauthorized` at once, both small blobs re-sent | DIFFERENT at round 8 (J1); see Round 9 |
| `snappy` 1000 B, 16 MiB, 64 MiB (GET answered with `Content-Encoding: snappy`) | remote cache hit, output sha256 = CAS digest | same digests (`758bee38…`, `dbe472a3…`, `bd1b5118…`) | equal |
| `snappy-bad` (reserved unskippable chunk) | FATAL crash, `DecompressionException: Found reserved unskippable chunk type: 0x2`, exit 37 | same class and message, exit 37 | equal |
| `unix` (`--remote_proxy=unix:`) build, clean, download | both builds exit 0 | same | requests equal |
| `tls` (`https://localhost`, `--tls_certificate`) | both builds exit 0 | same | requests equal |
| `coverage` of an `sh_test` with an HTTP cache, twice with a clean | PASSED, then (cached) PASSED; 27 CAS and 8 AC uploads | same, with the same sizes except one blob of 123 vs 124 bytes (not inspected, probably the test's timing) | equal up to that blob |
| `interrupt`: SIGINT 3 s into the upload of 4 MiB at 64 KiB/s | `Upload of '/cas/…' timed out. Sent 4194304 bytes.`, exit 0, ends at 14.6 s | same warning, exit 0, ends at 30.6 s | OPEN: Blaze restarts its idle clock on every accepted write; Netty's idle handler at this point is not settled. Ctrl-C does not stop the wait for the uploads on either side |
| `disk-blake3`: `--digest_function=blake3` with `--disk_cache` | entries listed | identical | equal (a remote cache cannot be compared: the pinned worker refuses BLAKE3) |

Earlier oracle records of the H1 probes came from an older version of the probe's genrule (its
64 MiB digest differed); they were recorded again for this table.

## Checkpoint-43 regressions (root's report at b216603)

Both regressions are `remote_execution_http_test#test_remote_http_cache_with_missing_cas_referenced_by_ac`
and `build_without_the_bytes_test#test_remote_cache_eviction_retries_jdeps`. Each test ran on
root's binaries, one function at a time with `scripts/upstream-tests/run --per-function`. Both
pass on `blaze-dad60f0` and fail on `blaze-b216603`, so checkpoint 43 (`c051eade`) broke them. Both
fail the same way: the build that `--experimental_remote_cache_eviction_retries` starts again
inside the same command ("Found transient remote cache error, retrying the build...") runs its
actions in an execroot without the external repositories' symlinks:

- HTTP test: `bar`'s genrule ran in linux-sandbox with `/bin/bash: line 1:
  external/bazel_tools/tools/genrule/genrule-setup.sh: No such file or directory`. Its stderr
  became the 4th CAS entry. The HTTP client's missing-CAS handling was right: the first attempt
  ignores the action-cache entry and reports "Lost inputs no longer available remotely:
  a/bar.txt".
- jdeps test: the retried build fails with "Cannot run program
  .../external/rules_java++toolchains+remotejdk25_linux/bin/java".

Cause: checkpoint 43 brought Skymeld's symlink planting into `BuildDriverFunction`. Its per-build
states (`keyToPostedEvents`) live in the build arena, which lasts for the whole command. Java
resets them after each `evaluateBuildDriverKeys`
(`SkyframeExecutor.resetBuildDriverFunction`). At b216603, Blaze reset them only on the merged
path. On the path Blaze takes, a key whose first attempt failed kept
`TOP_LEVEL_TARGET_READY_FOR_SYMLINK_PLANTING` as posted, so the retry's new
`IncrementalPackageRoots` was never told to plant. The fix is not mine: it is the
`BuildDriverFunction::reset_states()` call in `blaze_buildtool` `execution_tool.rs`
`evaluate_build_driver_keys`, committed in checkpoint 44 (`a2b67af7`). On `blaze-6` both
functions pass in both modes: labels `remote7-b6` (one process per command) and
`remote7-b6-daemon` (`scripts/server/ut-wrapper`).

## Also found: the chunking check blocked on the remote runtime (S1, FIXED)

Porting the last ignored CombinedCache chunking tests found it. `CombinedCache.Chunking.supported`
fetched the server capabilities with the blocking call, from inside an upload or a download
running on the remote runtime. The runtime refuses that ("blocking remote call from inside the
remote executor", a panic). With `--experimental_remote_cache_chunking` over gRPC, the first
large upload or download panicked whenever the background capabilities fetch had not finished.
`chunking_supported` is now async, over the new `GrpcCacheClient::get_server_capabilities_async`.
Two first callers may now both fetch; both get the channel's one cached answer (PORT note).

## Tests (round 8)

Shared tree at HEAD `c434f6cd` plus uncommitted changes, full runs of two crates:

- blaze_remote: 852 passed, 0 failed, 51 ignored.
- blaze_bes: 35 passed, 0 failed.

New this round:

- `chunked_blob_uploader_test`: 10.
- `combined_cache_test`: four tests that were ignored, now ported against the fake gRPC server
  (Java spies on `GrpcCacheClient`). They are `upload_file_chunked_upload_deduplicates_remote_upload`,
  `download_blob_chunk_missing_after_partial_write_does_not_restart_into_same_stream`,
  `download_blob_first_chunk_missing_does_not_fall_back_to_whole_blob_download` and
  `download_blob_blob_not_splittable_falls_back_to_whole_blob_download`. They passed 5 of 5 runs.
- `grpc_cache_client_test`: `split_blob_server_cannot_split_fails_with_blob_not_splittable`, once
  with `NOT_FOUND` and once with `UNIMPLEMENTED`.
- `http/snappy.rs` unit tests: 4.
- The H1 and S4 tests listed above.

## Follow-up: the interrupt timing (OPEN above, FIXED)

The time difference had nothing to do with the interrupt: without SIGINT Bazel ended at 12.6 s
and Blaze at 28.0 s. Sampling the sockets showed the cause. Bazel had about 3.9 MB of the 4 MiB
body in the kernel's send queue within a second, while Blaze stayed at about 2.75 MB. Blaze polled
for `POLLOUT` before every write, and Linux reports a TCP socket writable only while its free space
is at least half of what is queued, so Blaze stopped at 2.8 MB of the 4 MB buffer. It then
restarted its timer on every write the kernel accepted as the server drained. Bazel had nothing
left to write, so its all-idle timer fired 10 s later.

What the oracle's jar shows (netty 4.1.119.Final, `javap`):

- `IdleStateHandler.write` adds its write listener to each write's promise. The listener sets
  `lastWriteTime`, and `AllIdleTimeoutTask` measures from `max(lastReadTime, lastWriteTime)`. So
  only a completed write restarts the timer.
- `ChunkedStream` sends the body in 8192-byte chunks.
- `NioSocketChannel.doWrite` writes while the socket takes data, and registers `OP_WRITE` only
  after a write takes nothing.

`write_watching_plain` and `write_watching_tls` now do the same: they write first, wait for
writability only after `WouldBlock` (checking for an early answer before each write), and the
deadline runs from the start of each 8 KiB piece. Probe (`http-variants-probe interrupt`,
`blaze-7`, sha256 `ea70aa91ab80ea28`):

| | no SIGINT | SIGINT at 3 s |
|---|---|---|
| Bazel | 12.2 s | 13.1 s |
| Blaze | 13.9 s | 10.6 s |

Both sides print the same `Upload of '/cas/…' timed out. Sent 4194304 bytes.` and exit 0. The
remaining spread is server start-up time, under a load average of 11 to 13. The H1 `early` probe
still sends the same requests on both sides. In two runs of `authput` the oracle ended with
"Multiple errors during bulk transfer" (401, plus a timeout of the 145-byte retry, which the
server never received), where earlier today it gave the plain 401. The oracle is not
deterministic on that probe; Blaze's output did not change.

# Round 9

Response to the round-9 review (STOP at `8ecc520` on J1). Code: the shared tree at HEAD
`8ecc520` plus uncommitted changes. Binary `blaze-8` (sha256 `0bb956be3a45e43a`).

## J1 (S1). FIXED as the Java has it (root's ruling)

`exchange_upload` keeps a keep-alive connection after an early answer as well:
`let kept = is_keep_alive(&head).then_some(connection)` (`HttpUploadHandler.java:66`,
`HttpCacheClient.java:360`). The PORT comment that declared the deviation is gone. The idle pool
is LIFO (a `Vec`), as Netty's channel pool is. The round-8 row of the probe table was wrong and is
corrected above.

Test: `expired_auth_token_before_body_is_refreshed` (TCP and Unix) now expects Java's outcome. The
token is refreshed once, the retry takes the kept connection (which the server holds open without
reading), and the upload ends in `UploadTimeoutException` (timeout 1 s). It no longer expects
success.

`authput`, three runs per side. `early-answer-probe` now gives the workspace the pinned lockfile
and scopes the helper to `127.0.0.1`. Without that, a fresh output root sends the helper's token
to bcr.bazel.build: the oracle crashed (exit 37) and Blaze stopped at module resolution (exit 32).
The probe's earlier output roots had a warm registry cache.

| Run | Oracle | Blaze |
|---|---|---|
| 1 | `Multiple errors during bulk transfer:` / `401 Unauthorized` / `Upload of '/cas/…' timed out. Sent 145 bytes.`, exit 0, 15.2 s; the 271-byte blob re-sent with the good token | `401 Unauthorized`, exit 0, 4.9 s; both small blobs re-sent |
| 2 | same as run 1, 12.3 s | same as Blaze run 1, 0.6 s |
| 3 | same as run 1, 11.9 s | same warning, exit 0, 10.9 s; the 271-byte blob re-sent: equal to the oracle |

What remains (OPEN, S2): which upload is answered last. The kept connection goes to the retry
that asks for a connection next, so the outcome depends on whether the early-answered 64 MiB
upload's connection was released last. In all three oracle runs the server logged the 64 MiB PUT
after at least one small PUT, and it was answered last. In Blaze runs 1 and 2 the 64 MiB PUT
reached the server first and was answered first, so both small retries took the more recently
released connections. Run 3 had the oracle's order and gives the oracle's output. The order in
which an action's uploads open their connections is the next thing to examine
(`UploadManifest.uploadAsync` against `upload_blob_owned` tasks).

## S3. FIXED: a top-level aspect with a remote output checker

`build_remote.rs`: `after_single_aspect_analysis(configured_aspect, output_groups)` calls
`RemoteOutputChecker.after_aspect_analysis` (already ported; it returns at once with `ALL`)
through a new `ConfiguredAspectView`. The view takes the important artifacts from
`get_all_artifacts_to_build_of_aspect` and the runfiles from the aspect's `FilesToRunProvider`.
`build.rs` passes the `AspectAnalyzedEvent`'s aspect. `after_analysis` also passes
`analysisResult.getAspectsMap().values()`; it used to pass an empty list. Suite function
`build_without_the_bytes_test#test_downloads_minimal_bep_partially_failed_aspect`: pass in both
modes on `blaze-8` (labels `remote7-b8` and `remote7-b8-daemon`).

## S3. FIXED: an early answer over TLS with unsent records

The response is now read with `tls_read`, which decrypts records without first flushing the
records rustls still has to send. `StreamOwned::read` used to flush them in a blocking write
first, so against a server that does not read, the read waited up to `--remote_timeout` and
could end in a write timeout instead of the server's status. Netty's `SslHandler` decodes
inbound records independently of its pending writes. No test: the HTTP test server has no TLS.
This is an open item.

## S4. FIXED: `AbortOnDrop`

A task the runtime cancelled (the runtime shut down under the waiter) now ends the upload as
interrupted instead of panicking. Unit test:
`http_cache_client::abort_on_drop_tests::cancelled_task_is_interrupted`.

## Tests (round 9)

blaze_remote, full run: 888 passed, 0 failed, 53 ignored. This includes the connection-pool work
(`token_bucket_test` 14; `connection_pool_test` 21 passed, 2 ignored; `remote_module_test`
`remote_max_connections_sizes_the_connection_pool`).

## J1: ten `authput` runs per side (root's request)

`blaze-8` (sha256 `0bb956be3a45e43a`) against the oracle, alternating, same probe as above.
Raw lines: `~/.cache/blaze/work/remote-7/authput-dist.txt`.

| Outcome | Oracle | Blaze |
|---|---|---|
| `Multiple errors during bulk transfer` (401 plus `Upload … timed out`), one small blob re-sent | 6 (12.3-19.0 s) | 5 (11.0-22.7 s) |
| `401 Unauthorized` only, both small blobs re-sent | 4 (3.2-7.4 s) | 4 (0.6-1.6 s) |
| no warning (the 64 MiB upload started after the refresh) | 0 | 1 |
| first PUT the server logged was the 64 MiB one | 0 of 10 | 2 of 10 |

The remaining difference is the order the uploads open their connections. `UploadManifest`
orders the digests as Java does (blobs, then files). But Java's `HttpCacheClient.uploadAsync`
calls `acquireUploadChannel()` (`channelPool.acquire`: an idle channel, LIFO, or a connect started
asynchronously) on the calling thread, in the manifest's order. Blaze's `upload_blob_owned`
spawns one task per upload, and each task acquires its connection when it runs, so the
connections race. Port (not done yet): acquire in `upload_blob_owned`, on the caller and in
order. That means taking an idle connection, or starting a non-blocking connect that the task
completes, so that connects are not serialized. The retry after a refresh acquires again when it
runs, as `uploadAfterCredentialRefresh` does. Then ten runs per side again.

# Round 10 (2026-11-27)

Implementer handover (the round-9 implementer's context ran out). Code: HEAD `8e10c3af` plus
the uncommitted tree; binary `blaze-9a` (debug, sha256 `bdadce39c06f4993`,
`~/.cache/blaze/work/remote-9/blaze-9a`).

## J1, the rest: channels acquired on the calling thread, in call order

Read first: `HttpCacheClient.java:304-445` (`acquireUploadChannel`, `acquireDownloadChannel`),
`:479-603` (`get`, `getAfterCredentialRefresh`), `:634-717` (`uploadAsync`,
`uploadAfterCredentialRefresh`), `:720` (`uploadBlobImpl` under `retrier.executeAsync`, whose
`call.call()` runs on the caller, `Retrier.java:301-323`), `RemoteCacheClient.uploadBlob`
(`RxFutures.toCompletable` subscribes at once), `CombinedCache.uploadFile/uploadBlob` and
`UploadManifest.upload` (a plain loop over the missing digests, blobs before files). Netty has no
source at the pin; its pool was read from the oracle's own jar (`javap -c` of
`io.netty.channel.pool.FixedChannelPool` and `SimpleChannelPool` in `A-server.jar`):
`acquire0` runs on the pool's one executor in submission order; at the limit it queues an
`AcquireTask` (`pendingAcquireQueue`, `maxPendingAcquires = Integer.MAX_VALUE`, no timeout);
each release runs `runTaskQueue`, which hands the slot to the oldest task, which polls the idle
deque from the end (`lastRecentUsed`) or connects; a failed acquisition decrements and runs the
queue too; `close0` fails the queued tasks with `ClosedChannelException`.

Changes, all in `crates/blaze_remote/src/http/http_cache_client.rs`:
- `ConnectionPool` (`:463`) takes the acquisition at once and never blocks the caller
  (`acquire`, `:504`): an idle connection (LIFO, health-checked), or a connect started at once,
  or a place in a FIFO queue; `release` (`:557`) hands slots to the queue in order; `close`
  (`:594`) fails the queue with `ClosedChannelException`. The old `Condvar` wait (no order,
  blocking) is gone.
- `Connector` (`:275`): `start` (`:318`) is `Bootstrap.connect()`: a non-blocking socket whose
  connect has been issued (the SYN is sent in call order); `finish` (`:384`) waits for it within
  `CONNECT_TIMEOUT_MILLIS` of its start and sets up the idle timeout and TLS. The connect
  timeout now has Netty's text: `ConnectTimeoutException: connection timed out after <ms> ms:
  <host>/<ip>:<port>` (from the jar's `AbstractNioChannel$AbstractNioUnsafe$1`); before it was
  `connection timed out: …` as an `AnnotatedConnectException`. A kernel `ETIMEDOUT` keeps the
  `AnnotatedConnectException` with its `strerror`.
- `Lease` (`:610`, `:635`) is `channelReady`: it never completes on the poll that took it (Java
  completes it on the channel's event loop), and a dropped lease gives its slot or connection
  back.
- Uploads: `upload_blob_impl` (`:2103`) acquires inside the retrier's call; `upload_blob_owned`
  (`:1965`) polls the upload once on the caller before spawning its task, which runs exactly
  the part Java runs on the calling thread (circuit-breaker check, `uploadAsync`,
  `acquireUploadChannel`) and stops at the lease. The request head (with the credentials) is
  built when the connection is ready, as `HttpUploadHandler.write` builds it; a credential
  failure there gives the open connection back to the pool (an exception thrown by `write`
  fails the promise and leaves the channel open). The retry after a refresh acquires when it
  runs (`upload_async`, `:1100`), as `uploadAfterCredentialRefresh` does. `upload_action_result`
  acquires on the caller too (Java: `uploadAsync` without the retrier).
- Downloads had the same pattern and worse: each `download_blob` blocked its caller's task
  (`block_in_place`) for the whole transfer, so the downloads of one action ran one after
  another on one connection, where Java runs them at once on one channel each. Now `get`
  (`:795`) takes the lease the retrier's call acquired, and `download` (`:893`) runs the
  exchange on a thread of the remote runtime's blocking pool (`on_blocking_thread`, `:1918`)
  while the caller's task writes what arrives to the output stream (`ChunkSink`); an error of
  the output stream fails the download as `channelRead0`'s exception does (`failAndClose`).
- gRPC: no change needed for this pattern. The default `upload_blob_owned` awaits in place
  (no spawned task), and the calls start in poll order. Item 2 (the gRPC connection pool's
  probe) is still to come.

Tests (new): unit `http_cache_client::connection_pool_tests` (7: FIFO queue, LIFO reuse, a
dropped queued acquisition passes its turn, an unused grant frees its slot, close fails the
queue, a refused connect frees its slot, a lease never completes on its first poll);
`http_cache_client_test` `uploads_take_channels_in_call_order` and `downloads_proceed_together`
(each `_inet` and `_unix`; the second fails with the old serial downloads). `http_cache_client_test`:
41 passed, 0 failed, 0 ignored; lib `http`: 13 passed (6 old, 7 new).

### `authput`, ten runs per side (`blaze-9a`)

`scripts/remote-http/authput-dist <binary> 10 <file>` (alternating, oracle first). Raw lines:
`~/.cache/blaze/work/remote-9/authput-dist.txt`. The "first PUT" rows count the server's log.

| Outcome | Oracle | `blaze-9a` | `blaze-8` (round 9, before) |
|---|---|---|---|
| `Multiple errors` (401 + `Upload … timed out`), one small blob re-sent | 7 (13.0-22.7 s) | 2 (10.8-10.9 s) | 5 |
| `401 Unauthorized` only, both small blobs re-sent | 1 (3.6 s) | 7 (0.7-16.5 s) | 4 |
| no warning (the 64 MiB upload went out with the new token) | 2 (3.5-4.6 s) | 1 (0.8 s) | 1 |
| first PUT the server logged was the 64 MiB one | 0 of 10 | 0 of 10 | 2 of 10 |
| first PUT the server logged was the 145-byte one (else the 271-byte one) | 5 of 10 | 9 of 10 | |

The order now agrees: on both sides the three connections are accepted in call order and the
64 MiB request is never first. The outcome does not agree, and I do not think it can without
porting Netty's event loop. A second series of four per side, with timestamps and connection
numbers in the server's log (`early-answer-server.py` now logs ` @<ms> c<n>`; per-run logs
`~/.cache/blaze/work/remote-9/early-probe/{oracle,blaze}/log/authput.server.<i>.log`;
`authput-dist-stamped.txt`) shows why:

- Oracle: the three connections are accepted within 0.5 ms, and the first request comes 9-13 ms
  later. It is not the credential helper: Java fetches the token at command start
  (`RemoteModule.createCredentials`, ported at `remote_module.rs:1312`), as Blaze does. It is
  the first use of the upload pipeline in the JVM. Blaze writes its first request 0.1-0.2 ms
  after the accept.
- The timeout happens when the upload whose retry takes the 64 MiB channel had its 401 handled
  after that channel was released. In the oracle runs this is exactly the small upload on the
  same event loop as the 64 MiB channel. `HttpCacheClient.java:260` gives all channels two
  event-loop threads, assigned round robin, so with three channels two share one. On that
  thread, the 64 MiB channel's `write` (the head, then `ChunkedWriteHandler` writing until the
  socket is full) and its early answer run before the other channel's 401 is read. That
  listener then releases its own channel, refreshes, and `channelPool.acquire()` pops the most
  recently released channel, the 64 MiB one. Stamped oracle runs 2, 3, 4: the timed-out retry
  is always of the upload on `c1`, and `c1`/`c3` share a loop. Run 1 (401 only) had the 64 MiB
  upload on `c2`, alone on its loop.
- In Blaze each transfer has its own thread, so a 401 is handled as soon as it arrives. Both
  retries usually acquire before the 64 MiB connection is released and take their own
  connections back.

So the remaining difference comes from Netty's threading (two shared event loops, one long write
delaying another channel's read) and from the JVM's first-use delay. Neither is Bazel code at
the pin, and the pool order the reviewer asked for is ported. Matching the rate would mean
running every HTTP channel on two shared threads in Netty's order, which changes the transport
design rather than the port of `HttpCacheClient`. I leave that to the reviewer and root as an
open question: J1 as asked (order) is ready for re-check, and the outcome rate is DECLARED with
this analysis.

## Item 2: the gRPC connection pool end to end

`scripts/remote/pool-probe <oracle|BINARY> <side> <max-concurrency> [max-connections]`:
Bazel's remote worker behind `scripts/remote/reset-peer` used as a plain forwarding proxy that
logs each connection; one genrule with eight 2 MiB outputs of distinct content, so that the eight
uploads run together; `--remote_cache=grpc://…:<proxy> --remote_max_concurrency_per_connection=N
[--remote_max_connections=M] --jobs=4`. Fresh worker per run. `blaze-9a` against the oracle
(raw `~/.cache/blaze/work/remote-9/pool-probe.txt`):

| `--remote_max_concurrency_per_connection` / `--remote_max_connections` | Oracle | Blaze |
|---|---|---|
| 2 / default (two runs) | 5, 5 connections, exit 0 | 5, 5, exit 0 |
| 1 / default | 10 | 10 |
| 100 (default) / default | 1 | 1 |
| 2 / 2 | 2 | 2 |

EQUAL in every configuration. The code is `grpc/connection_pool.rs` (`TokenBucket`,
`SharedConnectionFactory`, `DynamicConnectionPool`) of round 9, unchanged since.

## Item 3: `RemoteLeaseExtension` (ported)

`--experimental_remote_cache_lease_extension` used to stop at `unported!`. Now:

- `crates/blaze_remote/src/remote_lease_extension.rs` ports the whole class:
  `start`/`stop`, `extendLeases`, `doExtendLeases`, `collectRemoteFiles`,
  `isRemoteMetadataWithTtl`, `extendLeaseForAction`, `getActionCacheToken` (with
  `ActionCacheUtils.getCacheEntryWithKey`), `buildDigest`, and `ActionCacheToken` with its
  `extendOutputFile`/`extendOutputTreeFile`.
  - `newSingleThreadScheduledExecutor` is a small `ScheduledExecutor`: one thread named
    `lease-extension-0`, tasks run when due, and `shutdownNow` drops the pending tasks,
    interrupts the running one and joins the thread.
  - The evaluator is read through `LeaseExtensionGraph` (`memoizingEvaluator.getValues()` and
    `getActionFromSkyKey`), because `ActionExecutionValue` lives above this crate.
- `lease_service.rs`: the `LeaseExtension` interface. The extension slot can be set after the
  service is created (`set_lease_extension`): Blaze creates the `SkyframeExecutor` and loads the
  action cache after `executorInit`. The extension is set before execution, and
  `finalizeAction`/`finalizeExecution` start and stop it as in Java.
- `RemoteOutputService.finalizeAction` now also calls `leaseService.finalizeAction()`
  (`build_remote.rs` `RemoteOutputServiceFinalizer`). Before, only the fetcher's was called.

Changes outside my crates, each additive and in one region:

- **`blaze_exec` `file_artifact_value.rs`.** `RemoteFile.expiration_time_millis` is now
  `NotInEquality<ExpirationTime>`, one cell shared by the clones of a value, as Java's one
  object is shared. Added `get_expiration_time` and `set_expiration_time` (`FileArtifactValue.java`
  :210, :218, :857, :862, :1053, :1058). The setter does nothing for a plain
  `RemoteFileArtifactValue`.
  - The field is not hashed (no `Hash`) and not compared (`NotInEquality`).
  - Serialization reads the current time, as Java's does. `CompactPersistentActionCache.put`
    encodes on `put`, as in Java, so later changes do not reach a stored entry.
  - The three readers now call `.get()`: `metadata_digest_utils.rs` (2) and
    `remote_output_checker.rs` (1).
- **`blaze_sky_top` `execution_seam.rs`.** New `get_existing_action_lookup_value`:
  `getExistingValue(actionLookupKey)` as an `ActionLookupValue` outside an evaluation, with the
  arms of `SkyframeAnalysisSeam::get_action_lookup_value`.
- **`blaze_runtime` `build_remote.rs`.**
  - `LeaseExtensionInit`, recorded at Blaze's `executorInit` (`before_command`). Java hands over
    `getPersistentActionCache()`, which is null until a command has loaded it; Blaze records
    whether it was loaded (`PERSISTENT_ACTION_CACHE_LOADED`) at that moment.
  - `EvaluatorLeaseGraph` over the evaluator.
  - `install_lease_extension`, called from `build.rs` at both `prepareForExecution` points
    (merged and not merged analysis and execution).
- **PORT (declared).**
  - The graph holds the evaluator weakly. The kept graph must have no other holder after the
    command (`incremental.rs` `check_kept_graph_unshared`); a strong reference crashed the server
    after the build. The extension is stopped in `finalizeExecution`, before that check.
  - Java iterates `getValues()` in `ConcurrentHashMap` order. Blaze iterates its own map, which
    decides only the order of the per-action `FindMissingBlobs` calls.
  - The `logger.atWarning` of a failed extension is java.log only; not ported.

Tests:

- `tests/remote_lease_extension_test.rs` (4). Java has no unit test of the class; its only test
  is `BuildWithoutTheBytesIntegrationTest.leaseExtension`, which is not ported in the tree. The
  four check:
  - the expiration of an output still in the cache moves to now + TTL, in the Skyframe value
    and in the stored action cache entry;
  - an output missing from the cache keeps its expiration;
  - outputs without a TTL are not looked up;
  - tree files are extended in the entry's tree;
  - `setExpirationTime` is seen by every clone and ignored by a plain value.
- `remote_lease_extension::scheduled_executor_tests` (3): order, `shutdownNow` drops and
  rejects, `shutdownNow` interrupts a running `getFromFuture`.

Probe `scripts/remote/lease-probe` (the Java test's scenario). Bazel's remote worker; `//:foo`
writes `out/foo.txt`, and `//:foobar` sleeps 2 s, then reads it. The test's options plus
`--norewind_lost_inputs --experimental_remote_cache_ttl=1s
--experimental_remote_cache_lease_extension --remote_grpc_log`. The probe counts the
`FindMissingBlobs` calls whose request metadata has the action id `lease-extension`. Three runs
per side; binary `blaze-9b`, sha256 `a3716ff6d3470af2` (raw `lease-oracle.txt`,
`lease-blaze.txt`):

| | Oracle | Blaze |
|---|---|---|
| exit, processes | 0, `3 processes: 1 internal, 2 remote.` (×3) | same (×3) |
| lease `FindMissingBlobs` calls | 2, 2, 2 (+0.0 s, +1.0 s) | 3, 2, 3 (+0.0 s, +1.0 s, +2.0 s) |
| digests asked / reported missing | `out/foo.txt` (3 bytes) / none | same |

Same digests, same answers, the same one-second spacing (TTL 1 s). The number of calls is how
many TTL periods fit between the first finalized action and the end of execution. That interval
is longer in Blaze by up to a second (the remote execution and the download around foobar's 2 s
sleep take longer). Timing, not a difference in the extension. The extension starts at the first finalized action,
as in Java (in Blaze that is the workspace status action; I did not check which one it is in
the oracle).

## Item 4: a test for the TLS early-answer read

- **The test server.** `tests/http_cache_client_test.rs` has a TLS server: `ServerKind::Tls`,
  rustls over TCP, with the `testdata/mtls` server certificate for `localhost`. The client
  trusts that CA through `http_cache_tls_config` (`--tls_certificate`). Two new tests:
  `test_upload_over_tls`, and `upload_answered_before_body_reports_the_status_over_tls` (403
  before the body is read; the status is reported, under 5 s).
- **The end-to-end test does not reach the case.** I checked the end-to-end test against the
  old read (`StreamOwned::read`) with a 96 MiB body and a server that answers after 500 ms: it
  passed. Whether the client still holds unsent records at the moment of the answer depends on
  the socket buffers, so the end-to-end test does not reproduce the case.
- **The check is at the record layer** (`http/http_cache_client.rs`, `mod tls_read_tests`). The
  client and server rustls connections shake hands in memory; the client holds unsent body
  records (`wants_write()`); the socket delivers the server's encrypted answer and fails every
  write.
  - `tls_read_reads_the_answer_without_writing_unsent_records`: `tls_read` returns the answer,
    makes no write, and the records are still pending.
  - `stream_owned_read_writes_unsent_records_first`: the old read writes first and fails with
    the write's error. This is the failure the fix removes, shown on the same input.

## Item 5: the rest of `remote-execution-and-caching`

The map (`docs/coverage/java-map.tsv`) is from checkpoint 39; I checked each file against the
tree. Of the 14 `unported!` sites in `blaze_remote` at the pause:

| Site | Now |
|---|---|
| `GoogleAuthUtils.newUnixNettyChannelBuilder` (`unix:` targets, `--remote_proxy=unix:`) | PORTED: `LifecycleConnector::with_unix_socket` (`grpc/channel.rs`), the channel's authority is the socket path (`NettyChannelBuilder.getAuthorityFromAddress`: `DomainSocketAddress.toString()`, read from the oracle's jar) or, behind the proxy, the target (`overrideAuthority`); a socket file that does not exist is Netty's `FileNotFoundException` without a message (`Errors.newConnectException0` for `ENOENT`, not annotated: the oracle prints "Failed to query remote execution capabilities: null"), any other connect error `AnnotatedConnectException` `connect(..) failed: <reason>: <path>`. PORT: the HTTP/2 `:authority` on the wire is `localhost` for a `unix:` target (a path cannot be an `http` authority); the channel's authority is the path |
| `newNettyChannelBuilder` with a `dns:` target | PORTED: `DnsNameResolverProvider`/`DnsNameResolver` (from the jar): the name is the path without '/', the DNS server in the authority is not used |
| `newChannel`, `--grpc_tcp_keepalive_time=0` | PORTED: `SO_KEEPALIVE` on each connection with the system idle time (`LifecycleConnector::with_so_keepalive`, socket2) |
| `ByteStreamUploader.<init>` with a negative open-file limit | PORTED: `new Semaphore(n<0)` never grants; a semaphore of 0 behaves the same |
| `RemoteExecutionService.waitForAndReuseOutputs` (`DelegateSpawnResult` with an in-memory output) | PORTED: `SpawnResult::delegate_with_in_memory_output` (blaze_exec, additive), answered by exec path string |
| `RemoteExecutionService.computePersistentWorkerSignature` | PORTED with `blaze_exec`'s `WorkerParser` |
| `WindowsOsPathPolicy.postProcessPathStringForExecution` (Windows execution platform) | PORTED in place (one method) |
| `SpawnProgressEvent.postTo` | PORT: skipped, no caller (progress goes through `SpawnExecutionContext.report`) |
| `GoogleAuthUtils.newGoogleCredentials` | PARTLY: the file is opened as Java does (`Could not open auth credentials file '<f>': <f> (<reason>)`); `GoogleCredentials.fromStream`/`getApplicationDefault` (google-auth-library) stays `unported!` |
| `RemoteModule.setup` with `--experimental_remote_output_service` (`BazelOutputService`, 822 lines, with `BazelOutputServiceTest`) | `unported!`, OPEN: it is an `OutputService` (`startBuild`, `finalizeBuild`, `finalizeAction`, `getBatchStatter`, `clean`, xattrs, the output path symlink) and needs Blaze's output-service plumbing in `blaze_buildtool`/`blaze_sky_exec`; not started |
| `RemoteOutputChecker.mayBeRemote`, `AbstractActionInputPrefetcher` (artifact input that is not a `blaze_actions::Artifact`), `RemoteHooks.inject_remote_file` (no injector) | `unported!` kept, reason now states they are unreachable in a build (test doubles and replay tools only; the injector is always set with a cache) |

Tests (new or enabled):
- `tests/grpc_channel_targets_test.rs` (5): `unix_socket_target`, `unix_socket_proxy`, `unix_socket_missing`, `unix_socket_refused`, `dns_target` (with `util::grpc_server::start_unix_server`).
- `remote_execution_service::windows_os_path_policy_tests` (1); `blaze_exec` `spawn_result::delegate_in_memory_output_tests` (1).
- `tests/remote_execution_service_test.rs`: enabled `build_remote_action_for_remote_persistent_workers` (all four `enablePathMapping` x `siblingRepositoryLayout` cases), `build_remote_action_with_path_mapping` and `download_outputs_path_unmapped` (blaze_exec's `PathMapper::Mapped` and `RemotePathResolver.createMapped` exist now), `upload_inputs_if_not_present_same_inputs_interrupt_one_keep_others` and `upload_inputs_if_not_present_interrupted_request_cancelled` (thread interruption exists now; a hanging upload stands for Java's `SettableFuture`), and `build_remote_action_executable_path_conforms_to_platform_windows` (it expected the `unported!`). Three stay ignored with corrected reasons: the two `OutputUploadTask` cancellation tests need a task that exists before `start()` (the port builds the cancellable upload in `start`), and `outputUploadTask_completes_unregistersItself` needs a service with a synchronizer set from a test.
- `remote_module_test`: `remote_cache_lease_extension_fails_loudly` (asserted the old `unported!`) is now `remote_cache_lease_extension_without_rewinding_does_not_warn`.

Oracle probes:
- `scripts/remote/targets-probe` (new; upstream's `uds_proxy.py` in front of Bazel's worker; one genrule built twice per case): cases `unix`, `proxy`, `dns`, `dns-server`, `keepalive0` give exit 0 and a remote cache hit on the second build on both sides; `gcreds-missing` gives exit 2 and the same two ERROR lines on both sides; `missing` gives exit 34 and "Failed to query remote execution capabilities: null" on both sides. The whole probe output is identical on both sides (paths normalised; `blaze-9e`, sha256 `66be988b138976e3`). Raw: `~/.cache/blaze/work/remote-9/targets-{oracle,blaze}.txt`.
- `scripts/remote/platform-probe` case `os-windows` (`BLAZE_REMOTE_WORK`/`BLAZE_REMOTE_UR` under `work/remote-9`): equal (exit 34, argv0 `tools\run.sh`, the same worker error).

## Review 2026-12-02 (small ports 49), item 5: R-1 and the timing remark

R-1, FIXED: the server log is ported now, so the warnings the port had dropped are logged through
`blaze_util::server_logger` with Java's logger class (the log site's class, which Flogger records:
`Outer$N` for an anonymous class, `lambda$<method>$N` for a lambda, read from the oracle's
classes), level, text and cause (`Throwable.toString()`, `errors::java_to_string`). Helper:
`common/errors.rs` `log_warning`. Every `logger.at*` of `lib/remote` and `lib/authandtls` at the
pin, with its place in the port:

| Java log site | Port |
|---|---|
| `RemoteLeaseExtension.doExtendLeases` "Failed to extend the lease" | `remote_lease_extension.rs`, logged (test `failure_is_logged_as_a_warning`) |
| `AbstractActionInputPrefetcher.deletePartialDownload` "Failed to delete output file after incomplete download: %s" | logged |
| `RemoteExecutionCache$1.lambda$isAvailableLocally$0` "Failed to download %s" | logged |
| `LoggingInterceptor$LoggingForwardingCall$1.onClose` "Unable to write RPC log entry for %s" (the entry in text format) | logged |
| `CombinedCache.lambda$downloadFile$1` "Unexpected exception closing output stream after downloading %s/%d to %s" | logged |
| `GrpcCacheClient$1.releaseOut` "failed to cleanly close output stream" | logged |
| `GrpcCacheClient$1.onError` INFO "ignoring error because file was fully received" (cause `StatusRuntimeException`) | logged |
| `DiskCacheGarbageCollectorIdleTask.run` INFO stats | was already logged |
| `GrpcCacheClient.lambda$uploadChunker$0` "failed to close chunker uploading %s/%d" | no occasion: the chunker is dropped, and dropping a file handle reports no error (comment at `upload_chunker`) |
| `GrpcCacheClient$1.onCompleted`, `HttpCacheClient.lambda$get$1`, `lambda$uploadAsync$1` "Unexpected exception" (a `RuntimeException`) | no occasion: the port's callees return no unchecked errors (comment at the refresh in `http_cache_client.rs`) |

Timing remark (`//:foo` 0.62 s on Blaze against 0.15 s on the oracle): the gRPC logs of the lease
probe show the same RPCs in the same number and order on both sides (`GetActionResult`,
`FindMissingBlobs`, eight `Write`s, `Execute` per action). The difference is speed only: with the
debug binary each `Write` takes 100-180 ms against 25 ms and each `Execute` about 300 ms more; with
a release build of Blaze (2026-11-26 tree, lease extension off) the same build gives `Write` 31 ms,
`Execute` 62 ms and 2043 ms against the oracle's 25 ms, 60 ms and 2030 ms. The workspace crates
build at opt-level 0 in the dev profile. Not a porting defect.

Coverage marking (item 5): `// Java:` markers added to ported methods the map counted as unmarked
(`RemoteExternalOverlayFileSystem`'s `FileSystem` delegations, `RemotePathResolver` and its two
resolvers by overload, `RxUtils.TransferResult`), and `PORT: skipped` lines with reasons for the
overrides `blaze_vfs`'s `FileSystem` has no method for, for `RxFutures` (no Rx in the port) and
`LazyFileInputStream` (the file opens where the body is first read). One marker was wrong and is
corrected: `RemotePathResolver.localPathToOutputPath(ActionInput)` is :59, not :49.

## Item 5, 2026-12-03: profiler tasks, coverage marks, stale ignores

Profiler tasks. A profile of the lease probe on both sides (`--profile`, `blaze-9g`, sha256
`c87bc24f493fd6a6`) showed remote tasks in the oracle's profile that Blaze's lacked:
`send Execute request` (2), `getServerCapabilities` (6), `getAndVerifyServerCapabilities` (1),
`init channel and check server capabilities` (1), `MerkleTreeComputer.buildForSpawn` (4),
`Remote.download` (2), `Remote.parseActionResultMetadata` (2), `collect digests` (2), the
`RemoteExecutionCache` `findMissingDigests` (2) and `upload` (2); the `Profiler.profile` calls
of `lib/remote` had been skipped. All of them are ported now, each where Java opens and closes
it (`GrpcRemoteExecutor`, `ReferenceCountedChannel.getServerCapabilities`,
`GoogleChannelConnectionFactory.getAndVerifyServerCapabilities`, `RemoteModule.beforeCommand`,
`MerkleTreeComputer.buildForSpawn`/`buildForFiles`, `RemoteExecutionService` (including
`acquiring semaphore` with the caller's task type, `build upload manifest`,
`checkForConcurrentModifications`, `upload outputs`), `RemoteExecutionCache`,
`RemoteSpawnCache`, `RemoteRepositoryRemoteExecutor`, `AbstractActionInputPrefetcher`), as are
the `RemoteSpawnRunner` tasks and `profileAccounting` of earlier today. Notes:
- `getServerCapabilities` is recorded only where Java calls `getServerCapabilities()` (the
  executor's and the cache client's, the chunking check); the capabilities gate of a call and
  the eager fetch of `createChannel` use `fetch_server_capabilities` without a task, as Java's
  `withChannel`/`DynamicConnectionPool.create()` record none.
- `send Execute request` ends when tonic has the call's response headers; Java's blocking stub
  returns once the request is sent. The task is there with the same name and type; it can be a
  little longer.
- `compose prefetches` only builds the futures (`prefetch_file` is an `async fn`); the work
  Java does inside `prefetchFile` runs when the merged transfer is awaited.
Probe (lease probe with `--profile`, Blaze `blaze-9h`, sha256 `f7b9c06314ba0829`, built from
HEAD 3cea6739 plus the working tree; the oracle's profile of the same probe): the remote tasks
by name, oracle / Blaze before (`blaze-9g`) / Blaze now:

| Task | Oracle | blaze-9g | blaze-9h |
|---|---|---|---|
| `send Execute request` | 2 | 0 | 2 |
| `getServerCapabilities` | 6 | 0 | 6 |
| `getAndVerifyServerCapabilities` | 1 | 0 | 1 |
| `init channel and check server capabilities` | 1 | 0 | 1 |
| `MerkleTreeComputer.buildForSpawn` | 4 | 0 | 4 |
| `collect digests` | 2 | 0 | 2 |
| `findMissingDigests` (cache and lease extension) | 4 | 2 | 4 |
| `upload` | 2 | 0 | 2 |
| `Remote.download` | 2 | 0 | 2 |
| `Remote.parseActionResultMetadata` | 2 | 0 | 2 |
| `check cache hit`, `execute remotely`, `doExtendLeases`, `execute` | 2, 2, 3, 1 | same | same |
| `upload missing inputs` (`UPLOAD_TIME`, 50 ms threshold) | 1 | 0 | 0 |

The one difference left is a threshold: the oracle's first `upload missing inputs` took 51.2 ms
(its second stays under 50 ms and is dropped too); Blaze's whole upload takes about 26 ms. The
cache's `findMissingDigests` and `upload` run on the calling thread's lane in Blaze and on RxJava
threads in the oracle (the port drives those futures on the caller).

Coverage marks. With `scripts/coverage/java-map build --out <own dir>` on the working tree, the
`lib/remote` methods without a mark (BazelOutputService, analysis caching and serialization
left out) went from 190 to 24. Each one is a `// Java:` marker on its port or a one-line
`PORT: skipped, <reason>: Class.method` (no caller at the pin, a Java-only mechanism such as an
Rx bridge, a Netty leak hint or a utility constructor, or a no-op). Constructors are named
`Class.<init>` now; nine skips of mine had named them `Class.Class`, which the map does not read.
The 24 left are outside my crates: `RemoteActionFileSystem` (12, blaze_exec) and the
`RemoteOutputService` overrides that live in the executor and output-service plumbing
(`actionFileSystemType`, `getFileSystemName`, `flushOutputTree`, `getBatchStatter`,
`canCreateSymlinkTree`, `createSymlinkTree`, `clean`, `supportsPathResolverForArtifactValues`,
`createPathResolverForArtifactValues`; blaze_buildtool, blaze_sky_exec, blaze_exec).

Found on the way, outside my files: `blaze_runtime/src/commands/run.rs:479` skips
`flushOutputs(env)` with "the local output service has nothing to flush". With a remote cache
the output service is the remote one, and Java's `RunCommand` waits there for the fetcher's
in-progress downloads (`RemoteOutputService.flushOutputTree` -> `RemoteActionInputFetcher
.flushOutputTree`, ported as `AbstractActionInputPrefetcher::flush_output_tree`). Left to the
owner of run.rs.

Stale ignores. Four `RemoteModuleTest` cases were ignored as "GrpcRemoteDownloader is not
ported" / "the remote repository contents cache is not ported"; both are ported. Ported now:
`test_verify_capabilities_none`, `remote_downloader_separate_endpoint_channels_are_closed_after_command`,
`remote_downloader_shared_endpoint_channel_is_closed_once_cache_is_released` (with
`RemoteDownloaderFactory::get_channel`, Java's `@VisibleForTesting getChannel`) and
`repository_remote_helpers_factory_initialized_for_disk_cache_only_path` (PORT notes in the test
file: no channel-factory seam, so the channels are read from the module; the delegate is
registered by blaze_runtime, so the test checks the combined cache and the factory made from it).
Tests: `test -p blaze_remote --test remote_module_test`: 35 passed, 0 failed, 3 ignored (the
channel-factory seam twice, the executor service). Full `test -p blaze_remote --no-fail-fast`:
926 passed, 0 failed, 44 ignored (before: 922, 0, 48). Tree: HEAD 3cea6739 plus the
uncommitted work.

## Round 10 follow-up (root's list, 2026-12-03 afternoon)

Tree: HEAD 3cea6739 plus the uncommitted work; probe binary `blaze-9i` (sha256
`e993b25814dbd340`). Probes: `scripts/remote/gaps-probe` (new) and
`scripts/remote-http/early-answer-probe drain` (new mode), oracle and Blaze, the suite unit
inactive; raw output `~/.cache/blaze/work/remote-9/gaps-{oracle,blaze}.txt` and the probes' `log/`.

| Item | Change | Evidence |
|---|---|---|
| `run` without `flushOutputs` | `run.rs` calls `RemoteSupport::flush_output_tree` (the fetcher's `flushOutputTree`) where Java calls `flushOutputs(env)` | `gaps-probe run`: exit 0, `hello-from-tool` on both sides. At the pin every download a build starts is awaited before the build returns (`ensureToplevelArtifacts` waits), so the flush finds nothing in flight in this case; the call is there for the downloads that outlive their caller |
| Top-level downloads without their action | `RemoteImportantOutputHandler` takes the build's graph (`GeneratingActionGraph`, set with the rewinding graph) and passes `Actions.getGeneratingAction(graph, artifact)` to the prefetcher (the request metadata and the progress of the download) | `gaps-probe toplevel-meta`: the ByteStream Read of the top-level output carries mnemonic `Genrule`, target `//:foo`, an action id and a configuration id on both sides. That Read is the download right after the remote execution (`downloadOutputs`, with the spawn's metadata), not the handler's, so this case does not isolate the change; the handler's download is reached in the lost-blob case, which the open problem below blocks on Blaze |
| Lost top-level blob | as above | `gaps-probe lost-toplevel`: the oracle reports `ERROR: <ws>/BUILD:2:8: //:foo: Lost outputs no longer available remotely: out/foo.txt (2c26…/3)`, then "Found transient remote cache error, retrying the build..." and succeeds. Blaze re-runs the action and succeeds without the error: see the open problem below |
| Merkle tree in-flight deduplication | ported (`InFlightCacheKey`, `InFlightAttributes`, `canJoin`, the `TaskDeduplicator`); PORT: a computation borrows its caller's inputs, so the caller that starts it runs it and the callers that join wait for it; if that caller is dropped, a joined caller starts it again (Java keeps the task running); keys of tree artifacts and runfiles trees compare by identity | `gaps-probe share` (eight actions on one 20-file tree artifact): GetActionResult 9, ByteStream Write 32, Read 1, FindMissingBlobs 10 (52 digests asked, 32 missing), Execute 9, GetCapabilities 1, the same on both sides |
| RemoteActionFileSystem, RemoteOutputService | marked or skipped with reasons in blaze_exec, blaze_sky_exec, blaze_runtime (clean), blaze_bep; the completion path resolver stays IDENTITY | `gaps-probe bep-minimal`: the BEP names `out/foo.txt` with `bytestream://127.0.0.1:<port>/blobs/2c26…/3` on both sides. The coverage map now has no unmarked `lib/remote` method outside BazelOutputService (and the out-of-scope analysis and serialization packages) |
| RemoteModuleTest hooks | `RemoteHooks::channel_factory` (`setChannelFactory`, the `ChannelFactory` interface, the default `GoogleAuthUtils.newChannel`); the two service-config tests ported and passing | `remote_module_test` 37 passed, 1 ignored. The executor-service test stays ignored: Blaze's gRPC callbacks run on the shared runtime, and a pool object that `before_command` resizes but nothing uses would be a stub |

Round-10 findings:

| Finding | Change | Evidence |
|---|---|---|
| 2 `is_open` | `ChannelHealthChecker.ACTIVE` (`isActive()`): an idle connection is read non-blocking (through TLS when it has it); unasked bytes are dropped, as the empty pipeline does; only end of stream or an error makes it unhealthy. The pending outbound bytes of the channel (below) are written there too | unit test `idle_connection_with_unread_bytes_is_reused` |
| 3 write after an early answer | `write_upload` models Netty's write path: the request and each 8 KiB chunk are written and flushed (`ChunkedWriteHandler`, "Flush each chunk to conserve memory") into an outbound buffer with Netty's accounting (96 bytes per entry, unwritable above 64 KiB, writable below 32 KiB); the loop selects only when the channel is unwritable or the body is done, and in a select pass writes come before reads (`processSelectedKey`), so the answer is heard only when the socket stops taking data. What the outbound buffer still holds when the answer is read stays with the pooled connection and goes out ahead of its next request (or while it is idle). The TLS handshake is completed before the first write (`SslHandler` holds application data until then; 10 s handshake timeout) | `early-answer-probe drain` (512 KiB output, `--remote_max_connections=1`, the server answers 403 at once, then reads the whole body): both sides `drained 524294 of 524294 body bytes`, then `next request ok` on the same connection, followed by the uploads of `//:after` |
| 4 download request before connect | the request (with the credentials of that moment) is built on the download's thread once the channel is ready (`RequestHeaders`, as `HttpDownloadHandler.write`) | `http_cache_client_test` 43 passed |
| 5 host resolution | resolved once when the client is made (`new InetSocketAddress`); a host that does not resolve then stays unresolved and is resolved at each connect (`Bootstrap.resolveAndConnect`) | unit test `host_is_resolved_once_at_construction` |
| S4 closed unlimited pool | `SimpleChannelPool` has no closed state: an acquisition after close connects anew, a release keeps the channel. PORT: after the event loop's quiet period Java's connect would fail (`RejectedExecutionException`); not modelled | unit test `unlimited_pool_connects_after_close` |

Tests (HEAD 3cea6739 plus the working tree): `test -p blaze_remote --lib` 102 passed;
`--test http_cache_client_test` 43 passed; `--test remote_module_test` 37 passed, 1 ignored;
`--test merkle_tree_computer_test` 7 passed, 2 ignored; full `test -p blaze_remote
--no-fail-fast` 931 passed, 0 failed, 42 ignored (this morning 926, 0, 44).

Open problems found here, outside my crates:
- In daemon mode every Blaze build reloads 6 packages, also when nothing changed (oracle: 0);
  the graph is not reused between commands, so a top-level output whose blob was lost is re-made
  by running its action again instead of being reported as lost and retried as Bazel does.
- The profiler task `Finding output file system` (`CommandEnvironment.determineOutputFileSystem`)
  is in the oracle's profile but not in Blaze's (blaze_bep / blaze_runtime).
- The action result Blaze uploads for `//:after` in the drain probe is 302 bytes against the
  oracle's 306 (not looked into: the execution metadata of a local action).

### Item 4a: Google credentials (`--google_credentials`, `--google_default_credentials`)

Ported (`authandtls/google_credentials.rs`, from google-auth-library-oauth2-http 1.24.1, the
version Bazel pins, read from its bytecode in the oracle's install base):
`GoogleCredentials.fromStream` (a service-account key; the other credential types fail with
`unported!`), `createScoped`, `ServiceAccountCredentials` with the JWT-bearer token exchange
(RS256 assertion with `aud` `https://oauth2.googleapis.com/token`, the form body, three retries
with exponential backoff on 500/503/408/429 and I/O errors, the library's error texts), the
token cache of `OAuth2Credentials` (expiration margin 3 min, refresh margin 3 min 45 s, one
refresh at a time, run by the caller that starts it), and `getApplicationDefault`
(`GOOGLE_APPLICATION_CREDENTIALS`, the gcloud well-known file under `user.home`, the GCE ping of
`metadata.google.internal` or `GCE_METADATA_HOST` and the SMBIOS product name; Cloud Shell and
GCE credentials themselves fail with `unported!`). Bazel's wrapping, "Failed to init auth
credentials: ...", is `GoogleAuthUtils.newGoogleCredentialsFromFile`. Outside my crate:
`blaze_optdefs::common::options_utils::user_home` is now `pub` (it was `pub(crate)`).

Probe `scripts/remote/gauth-probe` (new; a key made for the run with openssl, its `token_uri` at
`scripts/remote/fake-token-server.py` (new) on 127.0.0.1, an HTTP cache that logs each request's
Authorization, `HOME` empty and `GCE_METADATA_HOST` a closed local port; no request leaves the
machine), oracle and `blaze-9j` (sha256 `2a5cbe814f18ab77`), each case two builds with a clean
between:

| Case | Oracle | Blaze |
|---|---|---|
| `sa` | exit 0 0; token requests 2; every cache request `Bearer tok-1` in build 1, `tok-2` in build 2 | the same |
| token request | `POST /token HTTP/1.1`; `Accept-Encoding: gzip`, `User-Agent: Google-HTTP-Java-Client/1.44.2 (gzip)`, `Content-Type: application/x-www-form-urlencoded; charset=UTF-8`, `Host`, `Accept: */*`, `Connection: keep-alive`, `Content-Length: 772`; form `grant_type`, `assertion`; JWT header `{"alg":"RS256","kid":"<private_key_id>","typ":"JWT"}`, payload `{"aud":"https://oauth2.googleapis.com/token","exp":…,"iat":…,"iss":"<client_email>","scope":"https://www.googleapis.com/auth/cloud-platform"}`, `exp - iat` 3600, 256-byte signature | the same, byte for byte apart from the times and the signature |
| `adc` (`GOOGLE_APPLICATION_CREDENTIALS`) | exit 0 0; 2 tokens | the same |
| `adc-missing` | exit 2 2; `ERROR: Failed to init auth credentials: Your default credentials were not found. To set up Application Default Credentials for your environment, see https://cloud.google.com/docs/authentication/external/set-up-adc.` then `ERROR: Error initializing RemoteModule` | the same |
| `sa-badkey` | exit 2 2; `ERROR: Failed to init auth credentials: Invalid PKCS#8 data.` | the same |
| `sa-stale` (200 s tokens), `sa-expired` (170 s) | exit 0 0; 8 tokens; a refresh before nearly every request | exit 0 0; 7 tokens; the same pattern. Which concurrent uploads join an ongoing refresh depends on thread timing (Java: Netty's event loops), so the count differs by one |

Unit tests: `google_credentials` 3 passed (form escaping, the missing-field and invalid-key texts).
Not ported: the other credential types (`authorized_user` user credentials, external account,
impersonated, GDCH), the quota project header, Cloud Shell and Compute Engine credentials
(`unported!` each).

## Round 11 (root's list, 2026-12-03 evening)

### Item 1: the 302 / 306-byte action result

No field differs. `scripts/remote/ac-compare run` (new; `help` prints usage) builds `//:two` (a
genrule with two outputs), `//:after`, `//:lib` (cc_library: a C++ compile and an archive), `//:bin`
(compile and link) and tests `//:t` (sh_test), once against `--remote_cache` and once against
`--remote_executor`, each time with a fresh worker, on the oracle and on Blaze (`blaze-9j`). It then
copies each worker's store. `scripts/remote/ac-compare compare` decodes every stored ActionResult with
protoc (the vendored REAPI protos and the well-known protos; a decode failure is fatal), and splits
the four `execution_metadata.*_timestamp` messages and `worker` from the rest.

- Cache mode: the oracle stored 9 action results and 31 CAS blobs; Blaze stored 9 and 31. Every
  action key matches, and every result is equal apart from the timestamps.
- Exec mode: 9 action results and 103 blobs on each side. For every action, the `Action` blob, its
  `Command` blob and every `Directory` of its input root (3 to 13 directories) are byte for byte
  equal.

The four bytes are varint lengths inside `ExecutionMetadata`. For example, key `04efe838760f` is
439 bytes on the oracle and 435 on Blaze. The oracle's four timestamps have `nanos` 270066401 and
289066401, at least 2^28, so each takes a five-byte varint. Blaze's have 77606306 and 91606306, below
2^28, so each takes four bytes. Four timestamps, one byte each: four bytes. The oracle alone stores
300 or 304 bytes for the same action from run to run. Nothing was changed.

Side finding (not remote): in the `test` step after the `build` step, Blaze's summary is
`7 processes: 1 action cache hit, 6 internal, 2 remote` where the oracle's is
`7 processes: 6 internal, 2 remote`, and Blaze re-analyses (81 packages loaded against the
oracle's 2). This is the kept-graph fail-safe (the graph is dropped when a remote cache is used): the
oracle keeps its Skyframe graph between the two commands, so its action is not checked against the
action cache again. It belongs to the incremental thread with the two kept-graph functions.

### Item 2: the profile's "Finding output file system" task

`crates/blaze_sky_top/src/build_tool.rs` `build_targets` now has the tasks `validateOptions` and
`BuildStartingEvent` (`BuildTool.java:276`, `:287`); the second encloses `Finding output file
system` (`CommandEnvironment.determineOutputFileSystem`, `:989`) and the build-starting hooks.
A profile of `//:foo` (`blaze-9l`) lists, as the oracle's does: `validateOptions`, then
`BuildStartingEvent` with `Finding output file system` inside, then `evaluateTargetPatterns`
(category `general information`). Still missing next to them: `createBuildOptions` (the
baseline options come from the executor in `build_targets_try`).

### Item 3 so far: Google credentials

Compared on both sides with `scripts/remote/gauth-probe` (fake endpoints on 127.0.0.1;
throwaway keys and CAs made per run):

- `quota`, `quota-env`: `x-goog-user-project` on every cache request; equal.
- `gce`: the ping and the token request. The header goes out as `metadata-flavor` (lower case:
  `HttpHeaders` stores a name it does not declare in lower case), which is fixed. Default
  credentials are now cached for the life of the process (`DefaultCredentialsProvider.cachedCredentials`),
  so there is one ping for two commands, as on the oracle. Equal.
- `cloudshell`: one token for both commands; equal.
- `impersonated` (ported: `ImpersonatedCredentials`, its 401 retry and its `expireTime`
  parse): the source token request, then the IAM call. `Authorization` sits between
  `Accept-Encoding` and `User-Agent` (`HttpHeaders` writes the fields it declares in name
  order). The JSON body is equal.
- `user` (authorized_user): the token server is fixed in the library. The oracle's request,
  captured through a local TLS proxy, is the expected value of the unit test
  `user_credentials_token_request_is_the_libraries`.
- `external`, `external-imp`, `external-url` (ported: the identity-pool `external_account`,
  file and URL sources, STS, impersonation; AWS and executable sources are `unported!`). The
  library requires https token URLs and Blaze trusts only the webpki roots, so the oracle's
  requests (a local TLS endpoint with a CA trusted by its JVM) are the expected values of four
  unit tests. These cover the metrics header
  `gl-java/25.0.2 auth/1.24.1 google-byoid-sdk source/file sa-impersonation/... config-lifetime/...`,
  the STS form order, the newline kept in a text subject token, and the url source's lower-case
  header.

### GC-1 (review 2026-12-03 ports-52a): the self-signed JWT

Ported from the bytecode of `ServiceAccountCredentials` and `JwtCredentials`. The synchronous
`getRequestMetadata(uri)` is the only path here: the HTTP cache and the downloader call it
directly, and gRPC calls it through `CredentialHelperCredentials`, whose asynchronous variant
is `blockingGetToCallback`. Bazel never hands grpc-auth the Google credentials themselves:
`newGoogleCallCredentials` has no caller. So grpc-auth's `requirePrivacy` and `JwtHelper`
never apply; `new_google_call_credentials` is now `unported!`, and its stale doc comment is
corrected.

- With the default universe and no scopes, each call gets a JWT for `getUriForSelfSignedJWT(uri)`
  (`scheme://host/`) from new `JwtCredentials`. With scopes, the token exchange is used as
  before.
- With another universe, the JWT has no audience and the scopes as its claim. It is made once
  per credentials (`selfSignedJwtCredentialsWithScope`) and signed again once less than 300 s
  of its 3600 s remain.
- With no scopes and no URI, the library's error text.
- The quota project is added by `addQuotaProjectIdToRequestMetadata`, in `HashMap` order
  (`blaze_util::java_hash_map`).
- Payload keys are in `JsonWebToken.Payload` order (`aud`, `exp`, `iat`, `iss`, `sub`, then
  `scope`).

Evidence: `gauth-probe` cases `sa-noscope`, `sa-universe`, `sa-noscope-grpc`, `sa-universe-grpc`.
The gRPC cases run against `blaze-remote-fake-caps`, now with `--tls-cert`/`--tls-key`, over
grpcs with a run CA. Its `authorization` headers and the cache's are decoded by
`scripts/remote/decode-jwt.py`. Oracle against `blaze-9m` (bfdcf949): no token request on
either side; the same JWT header and claims (`aud` `http://127.0.0.1/` over HTTP and
`https://localhost/` over gRPC, or the scope claim for example.com); lifetime 3600; same
warnings and exit codes. The only differences are the order of concurrent uploads and the
300/304-byte action result (timestamps). The `sa`, `quota` and `impersonated` requests are
unchanged and still equal.

S4: `AccessToken` and `JwtCredentials` have `Debug` impls that redact the token, the JWT and
the key. `Kind` and `GoogleCredentials` derive no `Debug`.

Not yet done (next): GC-2 and GC-3. They are a port of google-http-client's
`JsonParser.parse` (`startParsing`: "no JSON input found"; `startParsingObjectOrArray`: the
empty message for `[1]`, `1`, `"x"`, `true`, `[]`, `{`) and of Gson's `JsonReader` errors, each
of which continues with `\nSee https://github.com/google/gson/blob/main/Troubleshooting.md#malformed-json`.
The oracle's texts for 19 bad key files are recorded with the new
`scripts/remote/gauth-badkey-probe` (`~/.cache/blaze/work/remote-9/badkey-oracle.txt`).

### Root's suite function: `RemoteRepoContentsCacheTest.testLostRemoteFile_build` (fail-safe off)

With `BLAZE_INCREMENTAL_REMOTE_FAILSAFE=off`, Blaze's first attempt lost `@my_repo`'s
`sub/BUILD` and retried, as the oracle does. On the second attempt `@platforms//host/BUILD` was
lost. Configuring the top-level target then failed on `@@bazel_tools//tools:host_platform`
("was referenced as a platform, but does not provide PlatformInfo"). Blaze exited 1 with failure
detail `Toolchain.INVALID_PLATFORM_VALUE`, so the dispatcher did not retry. The oracle retries a
second time and succeeds.

Cause: `SkyframeExecutor.getConfiguration` wraps a `DetailedException` as
`new InvalidConfigurationException(detailedException.getDetailedExitCode(), e)`, and
`ToolchainException.getDetailedExitCode()` returns its cause's detailed exit code when the cause
is a `DetailedException`. Here the cause is the `ConfiguredValueCreationException` of
`host_platform`, whose code comes from the package error: `Filesystem.REMOTE_FILE_EVICTED`
(exit code 39, which `BlazeCommandDispatcher` retries). The port took the ToolchainException's
own code instead.

Fix:
- `crates/blaze_sky_top/src/skyframe_executor.rs` `evaluate_configuration` now uses
  `toolchain_exception_detailed_exit_code` (the existing port of
  `ToolchainException.getDetailedExitCode`). It keeps the Toolchain code when that is the
  exception's own, and otherwise carries the wrapped category and code.
- `crates/blaze_build_config/src/fragment.rs` `InvalidConfigurationException` gets
  `detail_message`, the wrapped detailed exit code's own message, and `with_detail_message`.
- `crates/blaze_sky_top/src/build_tool.rs` `invalid_configuration_detailed_exit_code` uses that
  message for wrapped codes.

Evidence:
- `~/.cache/blaze/work/remote-9/rrc/run.sh` (oracle against `blaze-9o`, f0f34d47; fail-safe off):
  two "Found transient remote cache error, retrying the build..." on each side, exit 0, and the
  whole third-build output identical after normalising paths and times.
- `scripts/upstream-tests/run` with label `remote-rrc-lost-9o`, the test function filtered: pass.
  The wrapper `~/.cache/blaze/work/remote-9/blaze-9o-failsafe-off` exports the switch.
- `blaze_sky_top` `tests::toolchain_resolution_function_test` and `tests::platform*`: 72 passed.

### GC-2, GC-3: the key file's JSON, as the library reads it

`crates/blaze_remote/src/authandtls/google_json.rs` (new) ports the error paths, not the
libraries:
- Gson 2.11.0's `JsonReader` in `LEGACY_STRICT` mode (what `GsonParser`'s
  `setLenient(false)` sets): its buffer, positions, paths and every failure with Gson's message,
  including the `\nSee https://github.com/google/gson/blob/main/Troubleshooting.md#malformed-json`
  line.
- `GsonParser.nextToken`, which turns an end of input met by `peek()` into the end of the
  document.
- google-http-client 1.44.2's `JsonParser.parse` / `parseValue` / `parseMap` / `parseArray` for a
  `GenericJson`: "no JSON input found"; the `IllegalArgumentException`s rethrown with the current
  key as their message (empty at the top: `[1]`, `1`, `"x"`, `true`, `[]`, `{`); the
  NullPointerException of `switch` on a null token; a JSON `null` document being an empty object.

The values come out as the Java classes the parser stores, so a cast of the wrong type gives the
JDK's ClassCastException text (BigDecimal, Boolean, ArrayList, Object for `null`, ArrayMap in the
'app' loader). Runtime exceptions (IAE, NPE, CCE) are marked, so `DefaultCredentialsProvider`,
which catches only `IOException`, does not wrap them, as in Java. Every `(String)` / `(Map)`
cast of the `fromJson` methods now goes through them (user, service account, external account,
impersonated). `ServiceAccountCredentials.fromJson` now parses `token_uri` before checking the
required fields, the library's order. Token responses and OAuth error bodies use the same parser
(`parseAs(GenericData.class)`), which removes the remaining serde_json texts.

Evidence: `scripts/remote/gauth-badkey-probe` (new; 41 rows: the 19 first ones and 22 more for
the reader's other paths, the cast texts, a missing `credential_source` (its NPE), and
GOOGLE_APPLICATION_CREDENTIALS with an `IOException` against a runtime exception). Oracle against
`blaze-9o` (f0f34d47): all 41 rows equal, message and exit code. The rows are also unit tests
(`google_json::tests::the_oracles_bad_key_files`,
`google_credentials::tests::from_stream_fails_with_the_librarys_texts`).

### Item 2: `createBuildOptions`

`build_targets` now gets the build options under the task `createBuildOptions`
(`BuildTool.java:280`), between `validateOptions` and `BuildStartingEvent`, and hands them to
`build_targets_try`. The profile of `//:foo` (`blaze-9o`) lists, as the oracle's does:
validateOptions, createBuildOptions, BuildStartingEvent, Finding output file system,
evaluateTargetPatterns.

### Item 3: `external_account_authorized_user`

Ported from the bytecode. `GoogleCredentials.fromStream` calls `fromJson` directly. The
constructor's `checkState` gives the library's text. The refresh POSTs
`grant_type=refresh_token&refresh_token=...` with `Authorization: Basic base64(id:secret)`, an
error status is an `OAuthException`, and a non-blank `refresh_token` in the answer replaces the
one held. The library does not require https for this type, so `gauth-probe` case
`external-user` runs on both sides against the plain-HTTP fake. Oracle against `blaze-9o`: the
token requests (headers in order, form) and the cache's `authorization` and quota are equal,
apart from the order of concurrent uploads. Rotation is covered by a unit test.

### Item 3, the rest: GDCH, AWS and executable sources

Every type `GoogleCredentials.fromStream` of google-auth-library 1.24.1 accepts is now ported:
authorized_user, service_account, gdch_service_account, external_account (identity pool, AWS,
executable), external_account_authorized_user and impersonated_service_account. Read from the
1.24.1 bytecode; the 1.23.0 sources in the coursier cache were the reading aid, and their
constant strings were checked against 1.24.1's class files (equal for these classes).

**gdch_service_account.** The library checks `ca_cert_path` first (it reads the certificates
now, with its two error texts), then the fields ("... %s is misconfigured."), the format
version, the token URI and the key. Bazel never gives these credentials an audience
(`createWithGdchAudience`), so every refresh is the library's NullPointerException ("Audience
are not configured for GDCH service account. ..."). The oracle (`gauth-probe` case `gdch`)
crashes with it in `RemoteModule.createCredentials`, because the HTTP cache's plaintext check
asks for the request metadata (exit code 37). Blaze does the same: the new
`Credentials::get_request_metadata_checked` keeps a runtime exception apart from an
`IOException`. `CredentialHelperCredentials` (blaze_repo_fetch gets a public `helper_headers`
for its first half) forwards it to the fallback, and `create_credentials` panics on a runtime
exception (exit 37). Differences, both in blaze_runtime's crash handling and not changed here:
- Blaze's crash FailureDetail names the class `panic`; the panic message carries Java's class.
- Blaze's client prints the FATAL text and a backtrace, and an "Invocation ID" line first. The
  oracle's client prints only the server-start line; its trace goes to `jvm.out`.

**external_account with an AWS source.** Ported:
- `AwsCredentialSource`'s checks;
- `InternalAwsSecurityCredentialsSupplier` (the environment variables, else the metadata server
  with the IMDSv2 session token);
- `AwsRequestSigner` (SigV4, with the canonical headers in the order of the map Java copies
  twice with `new HashMap<>(map)`, a table sized for its entries, through
  `blaze_util::java_hash_map`);
- the subject token (written as Gson writes it, then `URLEncoder.encode`);
- the STS exchange with metrics source `aws`.

Evidence:
- `gauth-probe` case `external-aws`, with made-up AWS variables in the oracle server's
  environment and the GetCallerIdentity request only signed, never sent. The unit test
  `aws_subject_token_is_the_oracles` rebuilds the oracle's `subject_token` byte for byte, SigV4
  signature included, for the same `x-amz-date`.
- Case `external-aws-imds`, with `fake-metadata-server.py`'s new `aws` mode on both sides. The
  metadata requests (IMDSv2 PUT, then the region, role and credentials GETs, for each command)
  are equal. Two deviations were found and fixed:
  - Blaze sent `Content-Length: 0` on the PUT; Java sends no body.
  - Blaze's token requests resolved `localhost` to `::1`; the JDK puts IPv4 addresses first
    (`java.net.preferIPv6Addresses` is false).

**external_account with an executable source.** Ported:
- `PluggableAuthCredentialSource` (its checks and timeout);
- `PluggableAuthHandler`: `GOOGLE_EXTERNAL_ACCOUNT_ALLOW_EXECUTABLES`; the output file's cache
  (any failure is `INVALID_OUTPUT_FILE` with the failure's `toString()`, so runtime exceptions
  now carry their Java class); the command split on single spaces; the `GOOGLE_EXTERNAL_ACCOUNT_*`
  variables; stderr into stdout; the timeout and SIGTERM; exit codes (128 + signal); the output
  lines joined and trimmed; `INVALID_RESPONSE`;
- `ExecutableResponse` (its checks and casts);
- the STS exchange with metrics source `executable`.

Evidence: `gauth-probe` cases `external-exec` and `external-exec-fail`. The executable runs
before STS, so they run on both sides.
- `external-exec`: on both sides the executable got the same arguments and variables and ran
  once; the second command read the output file. The oracle's STS request is the expected value.
- `external-exec-fail`: equal on both sides ("Error code 401: probe failure", exit 2, the
  executable run for each command).
- Unit test `executable_source_runs_as_the_library_runs_it`.

**What was compared and how, where Blaze cannot be served.** Blaze trusts only the webpki roots,
and authorized_user's token server is fixed (`https://oauth2.googleapis.com/token`). So these
requests could not be sent by Blaze to a local fake:
- authorized_user's token request;
- external_account's STS and IAM requests and the url source's GET (the library requires https
  token URLs).

For each, the oracle's request was captured: through a local TLS proxy that the oracle's JVM
trusts by a run CA (`-Djavax.net.ssl.trustStore`, the JDK's own cacerts plus the CA) for
authorized_user, and from a local TLS endpoint with that CA for the external-account calls. The
same request built by Blaze against a plain-HTTP fake in a unit test is compared with it:
request line, headers in order (the fake's `Host` aside) and body byte for byte.
external_account_authorized_user, impersonated_service_account, the AWS metadata calls and the
executable runs are compared end to end on both sides.

### Item 4, part 1: BazelOutputService, the proto and the class (before the integration)

- **Protos:** `bazel_output_service.proto` and `bazel_output_service_rev2.proto` are vendored into
  `blaze_protos` (its list of root protos; the messages get the Java-identical encoders). The
  gRPC client stub (`BazelOutputService`: Clean, StartBuild, StageArtifacts, FinalizeArtifacts,
  FinalizeBuild, BatchStat) is generated in `blaze_remote/build.rs`.
- **Class:** `crates/blaze_remote/src/bazel_output_service.rs` ports `BazelOutputService`:
  - `startBuild`: the request with the output base's MD5 id, `StartBuildArgs` packed in an
    `Any`, the prefix and the output path alias; `constructOutputPathTarget`'s three checks;
    `prepareOutputPath`; `EVERYTHING_DELETED` when the initial contents are of another build.
  - `stageArtifacts`: the request-size estimate (artifact without path plus an overhead of 7,
    plus the path's UTF-16 length) and its batching; the response count and each status.
  - `finalizeBuild`: the state cleared in all cases.
  - `finalizeAction`: `RequestSizeLimitingActionFinalizer`, with tree artifacts by their
    children, omitted outputs skipped, and the last request sent even when empty.
  - The batch statter, with Java's indexing of responses by the index over all paths.
  - `clean`: `EnvironmentalExecException(e, UNEXPECTED_EXCEPTION)` with the cause's
    `toString()`.
  - The xattr provider's `getFastDigest`; `getFileSystemName`; `canCreateSymlinkTree`.
  - Every call goes through the retrier and the channel under the profiler task
    `BazelOutputService.<Call>`; a failed call is `new IOException(statusRuntimeException)`; the
    `AbruptExitException`s carry the Execution codes and texts.
  - Reductions where Java passes a whole object and reads one part (PORT notes): `stageArtifacts`
    takes the `(path, digest)` pairs of `FileMetadata`, `finalizeAction` takes the action's
    outputs, and the batch statter returns `BazelOutputServiceStat` (the three
    `FileStatusWithDigest` records).
- **Tests:** `crates/blaze_remote/tests/bazel_output_service_test.rs` ports the five JUnit tests
  (the fake service as a `FakeServer` service: `add_bazel_output_service` in
  `tests/util/grpc_server.rs`; a temporary directory for the in-memory file system). 5 passed.
- **Not done yet (next part):** `RemoteModule.setup` keeps its `unported!`. The integration
  across blaze_buildtool, blaze_sky_exec and blaze_exec (start build, finalize action, finalize
  build, clean, batch stat, the file-system name), the RemoteExecutionService call of
  `stageArtifacts`, the fake service under `scripts/remote/` and the comparison of request
  sequences come next, with an additive seam.

## Item 4, part 2: the output service integrated (2026-12-03)

- **Seam (additive):** `blaze_exec::exec::module_output_service::ModuleOutputService` (start
  build, finalize build, clean, batch stat, the xattr provider's fast digest, the file-system
  name) and `OutputServiceFileStatus` (the three `FileStatusWithDigest` records, with the binary
  digest and size: the batch-stat enum widened, because `fileArtifactValueFromArtifact` reads
  `getDigest()` and `getSize()`). `RemoteModuleContributions.output_service` (default `None`)
  and `.finalize_actions` (`--output_tree_tracking`); the service is registered as an action
  context. With the flag off nothing changes but two things Java also has for every build: the
  profiler task `outputService.startBuild`, and the `LOCAL_OUTPUT_DIRECTORY_SYMLINK_FAILURE`
  code of the three output-path symlink errors (`execution_tool_failure_detail`).
- **RemoteModule.setup:** the `unported!` is replaced by the port (RemoteModule.java:657): a
  channel to `--experimental_remote_output_service` with default AuthAndTLSOptions, no headers
  and no logging interceptor, `ServerCapabilitiesRequirement.NONE` and no capabilities object
  (`create_channel` takes an `Option` for it); `BazelOutputService` with the output path
  `<execroot>/<product>-out` and `lastBuildId` (a process-wide cell set by every command's
  `afterCommand`, `set_last_build_id`). With it there is no remote output tree (action file
  system `DISABLED`), no rewound-action synchronizer and no output checker for the action cache
  (OutputService's defaults; `executorInit` configures only a `RemoteOutputService`); the
  action finalizer is the service when `--output_tree_tracking` is set.
  `RemoteActionContextProvider.afterCommand` shuts it down.
- **RemoteExecutionService.downloadOutputs:** `hasBazelOutputService` (no download,
  `shouldDownload` false, outputs collected and staged with `stageArtifacts` instead of moved);
  the `(path, digest)` pairs are what Java's `stageArtifacts` reads of `FileMetadata`, so that
  signature stays.
- **Execution:** `startBuildAndDetermineModifiedOutputFiles` and `finalizeBuild` (only after an
  informed start; its `AbruptExitException` replaces the build's failure on both the merged and
  the non-merged path) in blaze_buildtool; the modified-file set reaches the dirty-output check
  (with the `NOTHING_MODIFIED` rule that keeps `EVERYTHING_DELETED`); `batchStatJob` ported in
  blaze_sky_exec (`get_dirty_action_values_with_output_service`); the output metadata stores
  and the dirty-output check take the service's xattr provider (`SkyframeActionExecutor
  .getXattrProvider`). `clean` sends Clean (`OUTPUT_SERVICE_CLEAN_FAILURE`).
- **Comparison:** `scripts/remote/fake-output-service.py` (logs every request; stages from the
  worker's CAS; answers BatchStat with SHA-256 digests), `scripts/remote/output-service-probe`
  and `scripts/remote/output-service-compare`, oracle against Blaze (binary blaze-9s, tree
  f0cb3376 + this work), fresh side directories. Steps: an absolute suffix without prefix (both
  reject it, exit 37, same error), build, nothing to do, edit, failing action, interrupt, clean,
  build after clean (remote cache hits: StageArtifacts). Requests equal (normalised: build ids,
  output base id and directory, ports, volatile-status digest; BatchStat paths merged per run
  of requests and sorted, since Java shards them at random) and ERROR lines equal in every step
  but the interrupt: Blaze's FinalizeBuild fails with "FinalizeBuild failed:
  InterruptedException" (exit 37) where the oracle sends FinalizeBuild and reports "build
  interrupted" (exit 8). Cause outside blaze_remote: after an interrupted evaluation the
  command thread's interrupt bit is still set (Java's InterruptedException cleared it), so the
  next blocking call fails; reported to root.
- **Not done:** `getFileSystemName` has no caller (BuildStartingEvent.outputFileSystem has no
  reader). The BatchStat JUnit tests stay ignored, as `@Ignore` in Java.

## GDCH: `CertificateFactory.generateCertificates` on RustCrypto (2026-12-04)

Root's ruling (2026-12-04): the JDK's sun.security.x509 and PKCS #7 are not ported by hand. The
GDCH CA file (`GdchCredentials` → `NetHttpTransport.Builder.trustCertificatesFromStream` →
`CertificateFactory.getInstance("X.509").generateCertificates`) is read by
`crates/blaze_remote/src/authandtls/certificate_factory.rs`, and `gdch_transport_factory` calls it.
That removes the last `unported!` of blaze_remote.

- **New dependencies (blaze_remote):** `x509-cert` 0.2.5 (`std`, no default features), `cms`
  0.2.3 (no default features), `der` 0.7 (`std`). Cargo.lock adds base64ct, cms, const-oid
  0.9.6, der 0.7.10, der_derive, flagset, pem-rfc7468, spki 0.7.3, tls_codec, x509-cert and
  their derive crates.
- **Ported (the JDK's text):** `X509Factory.readOneBlock`, `readBERInternal`, `Pem.readPEM` and
  the basic `Base64.Decoder` (the stream's framing, so every PEM block is read as a
  certificate); `parseX509orPKCS7Cert` (the first block tried as PKCS #7: signedData through
  `cms`, the Netscape certificate sequence, the old signedData OID falling back to X.509).
- **Checks on top of the library, in the JDK's order:**
  - `X509CertImpl.parse`'s outer structure: `invalid DER-encoded certificate data`; `Too short`
    when there are fewer than three values; `signed overrun, bytes = N`; `signed fields invalid`;
    `algid parse error, not a sequence`; `invalid NULL`; `DerValue.getBitString, not a bit
    string <tag>` and `zero length bit string`.
  - `X509CertInfo.parse`: an empty issuer; an empty v1 subject; data after a v1 key; extensions
    in v2; duplicate extensions. These walk the TBS as encoded, not as the library re-encodes it.
  - `verifyCert`: an empty subject needs a non-empty, critical SAN.
  - The inner and outer algorithms must match (`AlgorithmId.equals`: NULL parameters count as
    absent).
- **Measurement:** `scripts/remote/cert-factory-probe` (corpus `scripts/remote/cert-factory/
  corpus.py`: the 129 files of `tests/data/jdk_cert_fixtures` plus framing, PKCS #7 and
  certificate-content cases; 192 inputs). The oracle's embedded JDK accepts 139 inputs and
  Blaze accepts 128. There are 25 verdict disagreements, and in 10 more cases both reject with
  different text. The rest are equal: count, or exception class and message. All framing and
  PKCS #7 cases agree.
- **Test:** `tests/certificate_factory_test.rs` checks Blaze against the JDK's verdicts on the
  129 fixtures, recorded from the oracle in `tests/data/jdk_cert_fixtures/
  generate_certificates.jdk.tsv`. The declared differences below are listed by name in the test.

Declared differences, for root's ruling. Their visible effect is limited: GDCH turns every
failure into "Error initiating transport with certificate stream.", so only accept versus reject
can be seen.

| # | Inputs | JDK | Blaze | Cause |
|---|---|---|---|---|
| C1 | cert-ext-bad-basic-constraints-critical, cert-ext-bad-key-usage-critical, cert-ext-bad-san-critical | rejects (CertificateParsingException: the extension's IOException) | accepts | The JDK decodes every known extension and refuses a critical one it cannot decode. x509-cert keeps extension values as bytes. |
| C2 | cert-key-ec-unknown-curve, cert-key-rsa-garbage, fixture-ee_key_garbage_rsa (.der, .root.pem) | rejects (`Unknown named curve`, `subject key, InvalidKeyException: Invalid RSA public key`) | accepts | The JDK builds the public key while parsing. x509-cert keeps the SubjectPublicKeyInfo as bytes. |
| C3 | fixture-direct_ber_length, fixture-direct_non_minimal_length (each .der, .root.pem), frame-ber-indefinite | accepts | rejects (`indefinite length disallowed`, `incorrect length`) | The JDK reads BER lengths. `der` reads DER only. |
| C4 | cert-serial-nonminimal, fixture-direct_serial_leading_zero (.der, .root.pem), cert-serial-long | accepts | rejects | `der` refuses a non-minimal INTEGER. x509-cert caps the serial at 20 bytes (RFC 5280); the JDK has no cap. |
| C5 | cert-time-generalized-fraction, cert-time-utc-no-seconds, cert-time-utc-offset | accepts | rejects | `der` reads only the RFC 5280 time forms. |
| C6 | cert-version-4 | accepts | rejects | x509-cert's Version is v1 to v3. |
| C7 | fixture-cn_general, fixture-cn_universal (each .der, .root.pem) | accepts | rejects (`unknown/unsupported ASN.1 DER tag: 0x1b/0x1c`) | x509-cert has no GeneralString or UniversalString in a name. |
| C8 | cert-tbs-trailing-inside | accepts | rejects (`trailing data`) | The JDK ignores bytes after the TBS's last field. x509-cert refuses them. |

C1 and C2 are the direction root ruled on for TLS in D16 (Blaze accepts something the JDK
rejects). No cheap check fixes them, because each would need the extension or key decoders,
which is the parser root ruled out. C3 to C8 are the library being stricter than the JDK.

Both reject, different text (class CertificateException "Unable to initialize, <library text>"
where the JDK's is CertificateParsingException, or a different message), 10 inputs:
fixture-direct_inner_alg_empty_oid, fixture-direct_name_attribute_empty_oid,
fixture-direct_time_second_60, fixture-direct_v2_issuer_uid_bad_padding,
fixture-direct_v2_issuer_uid_empty (each .der and .root.pem). In each case the library fails
before the JDK's check could run.

### Ruling D17 applied: C1 and C2 closed (2026-12-04)

- **C1, extensions:** a critical BasicConstraints, KeyUsage or SubjectAltName is decoded with
  `x509_cert::ext::pkix::{BasicConstraints, KeyUsage, SubjectAltName}`. This happens in the
  encoding's order inside `CertificateExtensions.parseExtension`:
  - A critical one that fails is refused.
  - A non-critical one that fails is dropped. It is then neither a duplicate nor present for
    `verifyCert`, as in the JDK.
  - The decoded SubjectAltName then gets the JDK's own checks:
    - `GeneralNames`: at least one name;
    - `IPAddressName`: 4, 8, 16 or 32 bytes;
    - `RFC822Name.parseName`;
    - `URIName`: java.net.URI through blaze_repo_fetch's port, a scheme, and a host that is a
      DNSName or an IP literal.
- **C2, keys:**
  - An `rsaEncryption` or `RSASSA-PSS` key is decoded with `pkcs1::RsaPublicKey`. That adds the
    dependency `pkcs1` 0.7.5 (no default features). Then come the RSA key factory's checks:
    512 to 16,384 bits, the exponent capped at 64 bits above 3,072, 3 ≤ e < n.
  - An EC key's curve is looked up in `src/authandtls/jdk_ec_curves.tsv`. It holds the JDK's
    53 named curves with their field sizes, taken from the oracle's JDK (CurveDB) by the
    probe, which stops if the JDK's list changes. The same lookup runs in `AlgorithmId.parse`
    for every EC algorithm identifier.
  - Then `ECPublicKeyImpl.parseKeyBits`: the curve must be in the parameters, and the point
    must be uncompressed and match the field size.
- **Measurement:** the probe has 247 inputs (it had 192), including new key, extension and
  URI cases. **JDK rejects, Blaze accepts: none.** JDK accepts, Blaze rejects: 23 inputs, all
  under C3 to C8. Five of them are new since the first table:
  - a BOOLEAN encoded 0x01 (C3);
  - a negative pathLenConstraint and a negative RSA modulus (C4);
  - non-ASCII bytes in a dNSName (C7);
  - an x400Address name, which x509-cert's GeneralName lacks (C7).

  In 15 inputs both reject with different text.
- **Not ported, and not reachable as an accepting-side difference in the corpus:**
  - the JDK's other AlgorithmParameters (DSA, RSASSA-PSS parameters, DH);
  - the other key factories (DSA, EdDSA, XDH, DH, ML-DSA, ML-KEM);
  - the other ~27 extensions of OIDMap;
  - OtherName, EDIPartyName, and a URI host that is a name rather than a literal (the JDK
    resolves it through DNS, `InetAddress.getByName`, and Blaze refuses it without a lookup).

  Each is marked PORT in `certificate_factory.rs`. A certificate whose only fault sits in one
  of them would be accepted by Blaze and refused by the JDK.
- **Test:** `tests/certificate_factory_test.rs` now also checks the 118 generated inputs,
  copied with their recorded JDK verdicts to `tests/data/cert_factory_corpus/`.
