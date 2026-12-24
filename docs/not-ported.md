# Not ported, by ruling

Code of Bazel 9.3.2 that Blaze does not port because it only makes sense on a JVM, on another
operating system or inside Google (the user's ruling of 2026-12-03, docs/decisions.md). This file
is the whole list: a site leaves `unported!` for one of these behaviours only by a row here, and
a row gets here only by root's ruling on a thread's proposal
(`~/.cache/blaze/work/<thread>/not-applicable.tsv`). Reviewers check the list against the code:
a site marked `// PORT: not applicable, <date>` without a row is a finding.

## What Blaze does at such a site

- **A flag whose only effect is a report about the JVM** (a line of output, a file): the flag is
  accepted, the report is left out, and one WARNING names the flag and says why
  (`<flag> has no effect in Blaze: <reason>`). The command goes on. A build does not fail for a
  diagnostic it cannot give.
- **A flag that would change what the command does** and cannot be honoured: an ERROR naming the
  flag, and the command fails as Bazel fails for an option error (exit code 2).
- **A flag Bazel itself reads only to start or tune the JVM** (no effect visible in a command's
  output): accepted and ignored, without a message.
- **"Windows only" means code that needs a Windows host.** Code about a Windows target or
  execution platform (path policy, batch and PowerShell genrule commands) is reachable from a
  Linux host and is ported; it does not belong on this list.
- **A failure Bazel's own code already reports** (a library refusing an operation): Bazel's
  message through Bazel's path, as the first row below.

## Rows

| Ruled | Bazel (class, flag) | Why | Blaze does | Site |
| --- | --- | --- | --- | --- |
| 2026-12-03 | `CommandProfilerModule`, `--experimental_command_profile=alloc` and `=lock` | async-profiler's allocation and monitor events exist only in a JVM; the bundled library refuses them in another process | Bazel's own failure path: the error event `Starting JFR alloc profile failed: java.lang.IllegalStateException: <the library's message>`, no profile, the command goes on. `cpu` and `wall` are ported | `crates/blaze_runtime/src/command_profiler_module.rs` |
| 2026-12-04 | `SkyframeExecutor.runSkyfocus` / `getHeapSize`, `--experimental_skyfocus_dump_post_gc_stats` | it runs `System.gc()` and reports the JVM heap before and after focusing | the flag is accepted; the `Heap` line is left out; one WARNING: `--experimental_skyfocus_dump_post_gc_stats has no effect in Blaze: it reports the JVM heap after a garbage collection`. The node and action-cache metric lines stay | `crates/blaze_sky_top/src/skyfocus.rs` (`get_heap_size`) |
| 2026-12-04 | `WindowsSandboxedSpawnRunner`, `--experimental_use_windows_sandbox` with `--experimental_windows_sandbox_path` (`SandboxModule.setup`) | the Windows sandbox runs only on Windows | everything before the runner is ported (the flag, the availability probe). Where Bazel would register the `windows-sandbox` strategy, an option error naming `--experimental_use_windows_sandbox`: the flag would change how actions run and cannot be honoured | `crates/blaze_exec/src/sandbox/sandbox_module.rs` |
| 2026-12-04 | `SkyframeMemoryDumper.dumpFull`, `--experimental_skyframe_memory_dump` (`BuildTool.dumpSkyframeMemory`) | it sizes the JVM objects reachable from each node by reflection | the checks before it are ported with Bazel's errors (incremental state not tracked, unknown flags). Then the flag is accepted, no `skyframe_memory.json` is written, and one WARNING: `--experimental_skyframe_memory_dump has no effect in Blaze: it reports the sizes of JVM objects` | `crates/blaze_sky_top/src/build_tool.rs` (`dump_skyframe_memory`) |
| 2026-12-04 | the client's `--extra_classpath` startup option (`startup_options.cc`) | it adds jars to the server JVM's classpath | accepted; kept in the comparison of startup options, so a changed value restarts the server as in Bazel; otherwise ignored, without a message (a JVM start option with no effect visible in a command) | `crates/blaze_client/src/startup_options.rs` |
| 2026-12-04 | JVM stack frames in a reported exception (`Reporter`, the stack trace printed with an error) | the `at` frames are the JVM's | the exception's `toString` and its `Caused by:` lines are printed; the `at` lines are left out | `crates/blaze_events/src/reporter.rs` |
| 2026-12-04 | `GenericTypeHelperTest` (Java reflection over generic types) | the Rust compiler checks what the helper inspects at run time (superseded 2026-12-23: the class is dead at the pin, see the paragraph of that date) | the test is not ported; a `// PORT: not applicable` line names it | `crates/blaze_options/tests/generic_type_helper_test.rs` |
| 2026-12-04 | the profile's `Memory usage (Bazel)` counter and `minor GC` / `major GC` tasks (`MemoryProfiler`, `GarbageCollectionMetrics` feeding `Profiler`); added 2026-12-13: the `Garbage Collector` lane and its tasks, written from the JVM's GC notification (`PostGCMemoryUseRecorder.java:194`, task `HANDLE_GC_NOTIFICATION`); added 2026-12-23: the recorder's two INFO log lines on a full collection (`PostGCMemoryUseRecorder.java:220`, `:223`), which report the JVM's pool usage after the collection; added 2026-12-24: the recorder's INFO line per collector it listens to (`PostGCMemoryUseRecorder.java:110`, in the constructor's loop over the JVM's `GarbageCollectorMXBean`s), which names a JVM collector | they report the JVM's heap usage and garbage collections | not written to the profile; every other task name of a default build's profile is ported | the profiler's JVM listeners (not ported) |
| 2026-12-04 | the tail of HotSpot's thread dump on SIGQUIT: the VM's own threads, `JNI global refs: N, weak refs: M`, the heap summary | they describe the JVM | not written; the dump holds the "Full thread dump" header and Blaze's threads, written as one critical section, and `Thread dump failed: <error>` if the collection fails | `crates/blaze_runtime/src/jvm_signals.rs` |
| 2026-12-04 | Java stack traces in `--verbose_failures` messages of remote execution errors (five Java tests of blaze_remote) | the frames are the JVM's | the message without `at` frames; the five tests are ignored with a pointer here. Changed 2026-12-22: this row used to count a sixth test, `GrpcCacheClientTest.testVirtualActionInputSupport`, for its JVM heap measurement; that test is ported and passes (the heap reading comes from a counting allocator in the test binary), and it showed that Blaze held a virtual input whole in memory for the upload, which is fixed by porting `VirtualActionInputBlob` (`RemoteExecutionCache.java:246`, `:252`) | `crates/blaze_remote/tests` |
| 2026-12-04 | `StarlarkOS.getName`/`getArch` and the marker files' predeclared-input hash on systems other than Linux x86-64 (the JVM's `os.name`, `os.arch`) | Blaze is built for Linux x86-64 only | the two return `linux` and `amd64`, as the oracle on this platform; a build for another target fails at compile time | `crates/blaze_repo_rules/src/starlark/os.rs` |
| 2026-12-04 | the system-JDK fallback of the server javabase (`StartupOptions::GetServerJavabaseAndType`, step 3; `info java-home`) | it serves Bazel's distribution without a bundled JDK | `info java-home` returns `--server_javabase` if set, else the embedded JDK's path in the install base, as the oracle with an intact install base | `crates/blaze_runtime/src/commands/info/items.rs` |
| 2026-12-04 | remote analysis caching (`--experimental_remote_analysis_cache_mode=upload` or `download`; Skyframe value serialization and the frontier) | out of scope by the ruling of 2026-11-19, not a JVM matter: listed here so that every flag with a ruled behaviour is in one place | an option error on any build-like command: `--experimental_remote_analysis_cache_mode cannot be honoured in Blaze: remote analysis caching is not ported`, exit 2; `off` (the default) is accepted | `crates/blaze_sky_top` (`project.rs`, where Java evaluates the project file) |
| 2026-12-12; reason withdrawn 2026-12-23 | `--experimental_async_execution` (`BuildRequestOptions`; read by `QuiescingExecutorsImpl`, `DynamicExecutionModule`, `IncludeScanningModule`, `SkyframeActionExecutor`) | **A recorded deviation with a port owed, not a JVM-only item.** The reason first given here (JVM virtual threads, no counterpart in Rust) does not hold (`docs/reviews/2026-12-23-engine-exec-59.md`, R-1): what the flag switches is Bazel's own code (`WorkStealingThreadPoolExecutor`, `QuiescingExecutorsImpl.java:157-160`; the concurrency meter's two bounds, `SkyframeActionExecutor.java:372-379`; the cache-hit semaphore turned off, `:368-371`; a thread-per-task executor for dynamic execution, `DynamicExecutionModule.java:81-85`, and for include scanning with the shuffle turned off, `IncludeScanningModule.java:327-333`, `:372-376`), and Blaze ports other virtual-thread users onto ordinary threads (docs/decisions.md 2026-12-23 16:44 (d)). The port runs these on OS threads; of the flag's code only the meter's garbage-collection listener stays out (row of 2026-12-13). Until the port lands the flag is refused as the next column says, and the item is counted as missing in `docs/missing-features.md` | until the port lands: an option error on every command whose options have the flag: `--experimental_async_execution cannot be honoured in Blaze: it runs actions on JVM virtual threads`, exit 2 (`Command.Code.OPTIONS_PARSE_FAILURE`); an earlier option error is reported instead; `false` (the default) is accepted | `crates/blaze_runtime/src/dispatcher.rs` (beside the `use_action_cache` read) |
| 2026-12-13 | `Facts.getIndex` (Facts.java:132): `ctx.facts[k]` for a key that is not in a module extension's facts | Bazel returns a raw Java null into the Starlark evaluator, a JVM accident and not a Starlark value: it prints as `null`, a local assigned it reads as unbound, `==` and `type()` crash the server with a NullPointerException (exit 37). Reproducing all seven recorded cases needs a compare on every write to a local slot of the interpreter, on its hottest path (size report `~/.cache/blaze/work/debugger-fix/facts-null/size-report.md`; oracle lines `~/.cache/blaze/work/server-5/staged/facts-null/ORACLE.txt`). `k in ctx.facts` and `ctx.facts.get(k)` are ported and are what a `.bzl` file uses to test for a key | A Starlark evaluation error at the index expression that names the key and this row (the module extension fails, exit 7); never a value | `crates/blaze_repo_rules/src/bzlmod/facts.rs`, `Facts::at` |
| 2026-12-13 | `UnixFileSystemTest.testInputStreamIsFileInputStream` and `testOutputStreamIsFileOutputStream` (UnixFileSystemTest.java:169/:176; tests only) | they assert the JVM class of the stream object (`isInstanceOf(FileInputStream.class)`); a Rust `Box<dyn Read + Send>` has no runtime class, and the Java callers that depend on the class (`DiskCacheClient.syncFile`, `LazyFileOutputStream.syncIfPossible`, `ChunkedBlobUploader`, `HttpCacheClient`) are ported by path | the two tests are kept as `#[ignore = "not applicable …"]` with their bodies' intent stated; the product has nothing to port | `crates/blaze_vfs/tests/unix_file_system_suite_test.rs` |
| 2026-12-13 | `remote/util/RxFutures` and `RxFuturesTest` (14 tests) | An adapter between two Java async libraries (RxJava `Completable`/`Single` and Guava `ListenableFuture`); the port's transfers are one kind of Rust future, so there is nothing to adapt | No adapter. The two behaviours the tests pin hold in the port and are tested there: cancelling the consumer cancels the source (`async_task_cache.rs` `Subscription::drop`, `http_cache_client.rs` `AbortOnDrop::drop`; tests `execute_dispose_cancelled`, `execute_dispose_when_multiple_subscriptions_cancelled`, `dropping_the_waiter_aborts_the_task`), and a cancelled source fails the consumer (`async_task_cache.rs` Aborted to `CancellationException`, `AbortOnDrop::poll`; tests `shutdown_now_cancel_in_progress_tasks`, `cancelled_task_is_interrupted`) | `crates/blaze_remote/src/util/rx_utils.rs:17` |
| 2026-12-13 | `remote/NativeSslTest` (1 test) | It asserts that netty-tcnative's JNI OpenSSL provider loads (`SslProvider.OPENSSL`); Blaze's TLS is rustls (decision of 2026-11-18), so there is no provider to load | No test; TLS behaviour is covered by the remote crates' own TLS tests | none (test only) |
| 2026-12-13 | `StarlarkProviderTest.schemafulProvider_optimizeField` (1 test) | It asserts only the storage form of a field: that a depset given to a schemaful provider is kept as its `NestedSet` (`isSameInstanceAs(depset.getSet())`, `StarlarkProvider.optimizeField`, StarlarkProvider.java:544 and :566-569). Blaze keeps the depset value itself; `getValue` re-wraps in Java, so no Starlark program can tell the two apart (Depset.java:161-165, :554, :559; oracle probe `~/.cache/blaze/work/server-5/empty-depset-oracle.txt`) | The test is kept as `#[ignore = "not applicable (root, 2026-12-13, storage form) …"]` in `blaze_packages starlark_defs/provider.rs`; `schemaful_provider_with_depset` is ported and passes | none (test only) |
| 2026-12-13 | JDK GSS/Kerberos proxy authentication (`sun.net.www.protocol.http.NegotiateAuthentication`, `spnego.NegotiatorImpl`; JDK 25.0.1; no Bazel class, no Bazel test) | Bazel hands the JDK only a user and password (`ProxyHelper`); a SPNEGO token comes from the JVM's own Kerberos machinery (ticket cache, JAAS configuration), which exists only in a JVM. Root's ruling, class C; the user may reverse it | `NegotiateAuthentication.isSupported` is always false: a `Negotiate` or `Kerberos` proxy challenge is skipped and the choice goes on to Digest, NTLM, Basic, as the oracle does without Kerberos credentials (recordings `https-407negotiate`, `https-407multi`, `http-407multi`). Difference: an oracle whose JVM has usable Kerberos credentials answers with a token where Blaze goes on to the next scheme | `crates/blaze_repo_fetch/src/downloader/jdk_http_auth.rs` `select_challenge`; tests `proxy_authentication_test.rs` `https_407negotiate`, `https_407multi`, `http_407multi` |
| 2026-12-13 | protobuf-java 33.4 `TextFormat` features without a Bazel caller: extension registries in text parsing (`TextFormat.merge`/`parse` and `Parser.merge` with an `ExtensionRegistry`, TextFormat.java:1834, :1848, :2119) and in printing (`Printer.usingExtensionRegistry`, :297); `TextFormatParseInfoTree` (`Parser.Builder.setParseInfoTreeBuilder`, :1983); the `java.util.logging` warnings of allow-unknown parsing (:2090, :2105). Nine `TextFormatTest` tests | No Bazel code reaches them: the three callers that parse text format (`PlatformUtils.java:132`, `Scrubber.java:76`, `InvocationPolicyParser.java:49`) pass no registry, no ParseInfoTree builder and no allow-unknown option; no caller that prints uses `usingExtensionRegistry`; every `ExtensionRegistry` use at the pin is the empty registry for binary parsing. Root's ruling, class C; the user may reverse it | The default path is ported and tested: a `[name]` field without a registry is an unknown extension (`test_parse_errors`, `test_parse_delimited_group_like_invalid_extension`), an unknown field is an error, an extension inside an `Any` payload prints as an unknown field. The nine tests stay `#[ignore = "not applicable (root, 2026-12-13, no Bazel caller): …"]` with stub bodies naming the Java test and line | `crates/blaze_protos/src/text_format.rs:837`; `crates/blaze_protos/tests/text_format_test.rs` |
| 2026-12-13 | Object.getClass() of a Starlark value whose Java class blaze_build_config cannot decide from the value: a provider instance other than struct() (StarlarkInfoWithSchema or StarlarkInfoNoSchema by its provider's schema; DefaultInfo and OutputGroupInfo instances by contents), a Provider other than struct (17 classes), a transition (5), a rule (2); types-probe/types.tsv, 73 oracle rows | The class is named only in the first line of a JVM ClassCastException, which Bazel 9.3.2 throws when a transition writes such an object into --experimental_bytecode_optimizers (JavaConfiguration.<init>, JavaConfiguration.java:142/:143) and then crashes with exit 37; the crash's stack trace is already ruled not applicable (jvm, 2026-12-04); naming the class would need a Java class registry through five crates (root, 2026-12-13). | Crashes at the same place with exit 37 and the same message shape, 'class <X> cannot be cast to class <T> (<X> and <T> are in unnamed module of loader 'app')', where <X> is the marker '<Starlark value of type '<type>'; Java class not applicable>' (every candidate class is in the app loader's unnamed module, so the module clause is exact). Where the value decides the class, Blaze names it: struct() instances (StarlarkInfoNoSchema, or StarlarkInfoWithMessage with a custom message), the struct provider (StructProvider), a list (MutableStarlarkList), and the one-class types of blaze_util::java_class. A list made immutable by a builtin, such as "ab".elems(), is named MutableStarlarkList where Java names its immutable list class (RegularImmutableStarlarkList in types-probe/types.tsv string_elems; also ImmutableSingletonStarlarkList, LazyImmutableStarlarkList); the class is not kept once the value is frozen (root, 2026-12-13: a ruled deviation in a crash line). | crates/blaze_build_config/src/starlark_transition.rs java_class_name (via function_transition_util.rs erased map key/value); read at crates/blaze_build_config/src/fragments/java_configuration.rs JavaConfiguration::new |
| 2026-12-13 | SpawnIncludeScanner (remote include extraction: grep-includes run as a spawn; SpawnIncludeScanner.java, IncludeParser.extractInclusions remote branch IncludeParser.java:871, IncludeParser.processIncludes, LocalOutputService.isLocalOnly); reached only when CcToolchainInfo carries grep_includes | inside Google: in Bazel the tool is always null. rules_cc cc_toolchain.bzl:78-80 sets grep_includes only `if not semantics.is_bazel`; the builtins' semantics.bzl:67 gives `_grep_includes` no default; the only other way is rules_cc's CcToolchainInfo constructor (cc_toolchain_info.bzl:90/:144), documented "INTERNAL API, DO NOT USE!" (root, 2026-12-13) | When grep_includes is set and SpawnIncludeScanner.shouldParseRemotely would be true (a file over --experimental_remote_include_extraction_size_threshold, default 1000000 bytes, or one that cannot be statted; every file under a known root with the threshold 0), the C++ compile action fails with the error `grep_includes cannot be honoured in Blaze: remote include extraction (SpawnIncludeScanner) is not available`, a UserExecException with FailureDetail Spawn.Code.NO_USABLE_STRATEGY_FOUND (exit code 1, a build failure); the same failure, after Java's rate-limited warning `Falling back on remote parsing of <path> (cause <message>)`, when grep_includes is set and reading the file fails (IncludeParser.java:893-910). Java has no failure here; the code is Blaze's choice (root, 2026-12-13) because the spawn Java would run has no strategy in Blaze. Otherwise the include scanner parses the file locally, as Java does. --experimental_inmemory_dotincludes_files and --experimental_remote_include_extraction_size_threshold are accepted without a message: their only effect is on this path, and Bazel gives none when grep_includes is null | crates/blaze_rules/src/includescanning/include_parser.rs (IncludeParser::extract_inclusions_from_file); crates/blaze_rules/src/includescanning/mod.rs (PORT lines); crates/blaze_exec/src/exec/symlink_tree_strategy.rs:55 (isLocalOnly) |
| 2026-12-22 | `IncludeHintsFunction` (include hints for include scanning: `IncludeHintsFunction.java`, registered by `IncludeScanningModule.java:141` and `:148-150`, read under `useIncludeHints` at `:115` and `:291`) | never registered in Bazel: `IncludeScanningModule.getIncludeHintsFilename()` (`:90`) returns null and nothing overrides it (bare-name grep over `src/`: the declaration and its two calls at `:115` and `:141`, by the patch owner and repeated by root); no test at the pin | nothing: the function is not registered and include scanning runs without hints, as in Bazel | `crates/blaze_rules/src/includescanning/mod.rs` (the `PORT: skipped` line) |
| 2026-12-22 | Swig include scanning (`SwigIncludeScanner`, `SwigIncludeParser`, `IncludeScanningModule.SwigIncludeScanningContextImpl.extractSwigIncludes` at `IncludeScanningModule.java:187`) | no caller at the pin: `extractSwigIncludes` has only its declaration in the interface (`rules/cpp/SwigIncludeScanningContext.java:42`) and its implementation (`:187`); nothing looks the context up, and no rule of Bazel's creates a swig action (bare-name greps over `src/` by the patch owner, repeated by root); no test at the pin | nothing: the context is registered as Java registers it (`:102`, `:106`), and no action asks for it | `crates/blaze_rules/src/includescanning/mod.rs` (the `PORT: skipped` line) |
| 2026-12-22 | `GcThrashingDetector` and `GcChurningDetector` (`--gc_thrashing_limits`, `--gc_thrashing_threshold`, `--gc_churning_threshold`, `--gc_churning_threshold_if_multiple_top_level_targets`; built by `MemoryPressureModule.java:49-50`, read at `GcThrashingDetector.java:80-86` and `GcChurningDetector.java:74-75`, called by `MemoryPressureListener` on the JVM's garbage-collection notifications) | they watch the JVM's collector (tenured space still above a threshold after full collections; the share of wall time spent collecting) and halt Bazel with an OOM exit; a process without a collector has no such event | the four flags are accepted and have no effect, without a message; Blaze never exits through these two detectors (found by `scripts/coverage/option-readers`, 2026-12-22: no reader of the four fields outside the options crate) | `crates/blaze_optdefs/src/command/memory_pressure_options.rs` |
| 2026-12-22 | `--heap_dump_on_oom` (`BlazeRuntime.fillInCrashContext`, `BlazeRuntime.java:1627`; `CrashContext.setHeapDumpPath`; `BugReport.java:288-290`, `:382-385`) | on an OOM crash it writes a JVM heap dump to `<output_base>/<command id>.heapdump.hprof` | the flag is accepted; no dump is written, and the OOM message does not get the sentence `An attempt will be made to write a heap dump to <path>.` | `crates/blaze_runtime/src/bugreport.rs` (`handle_crash`, the `PORT: no heap dump` note) |
| 2026-12-22 | `--jvm_heap_histogram_internal_object_pattern` (`MemoryPressureOptions`; read at `BlazeRuntime.java:645`, `SkyframeExecutor.java:4708` and `:4795`, `UsedHeapSizeAfterGcInfoItem.java:46`) | the pattern selects JVM-internal filler objects in a heap histogram (`HeapOffsetHelper.getSizeOfFillerArrayOnHeap`), whose size Java subtracts from the used heap | the flag is accepted and not passed on: the memory profile's figures have no such correction (`MemoryProfiler.setStableMemoryParameters` keeps only the stable-heap parameters), and the Skyfocus `Heap` line is already left out (the 2026-12-04 row above) | `crates/blaze_util/src/profiler/memory_profiler.rs`, `crates/blaze_runtime/src/runtime.rs` (the `PORT:` notes) |
| 2026-12-22 | the other options of `RemoteAnalysisCachingOptions` (`--experimental_analysis_cache_service`, `--experimental_analysis_cache_enable_metadata_queries`, `--experimental_analysis_cache_key_distinguisher_for_testing`, `--experimental_analysis_cache_server_checksum_override`, `--experimental_remote_analysis_cache_max_batch_size`, `--remote_analysis_json_log`, `--serialized_frontier_profile`) | Java reads them only in `RemoteAnalysisCachingDependenciesProviderImpl`, built only when the mode is not `off` (`BuildTool.java:1310-1314`), and in `tryWriteSkycacheMetadata` (`BuildTool.java:1068-1079`), which returns at once in Bazel because `getSkycacheMetadataParams()` is null (`RemoteAnalysisCachingServicesSupplier.java:74`) | accepted and unread; with the mode `off` they have no effect in Bazel either, and any other mode is the option error of the 2026-12-04 row | `crates/blaze_optdefs/src/command/remote_analysis_caching_options.rs` |
| 2026-12-22 | `--experimental_inmemory_dotincludes_files` (`IncludeScanningOptions.inMemoryIncludesFiles`, read only at `IncludeScanningModule.java:363`, `SpawnIncludeScanner.setInMemoryOutput`) | it only changes how the grep-includes spawn returns its output, and that spawn is never made in Bazel (the `SpawnIncludeScanner` row of 2026-12-13) | accepted and unread | `crates/blaze_rules/src/includescanning/mod.rs` (the `PORT: skipped` line naming `SpawnIncludeScanner.setInMemoryOutput`) |
| 2026-12-13 | ActionConcurrencyMeter.handleNotification (src/main/java/com/google/devtools/build/lib/actions/ActionConcurrencyMeter.java:190), with the listener registration of ActionConcurrencyMeter.<init> (:112-116) and its removal in stop (:123-131) | It is the JVM's garbage-collection notification (GarbageCollectionNotificationInfo, MemoryMXBean heap usage): a heuristic that lets more actions start than minActiveAction when the last GC freed enough heap per action. Blaze has no garbage collector to listen to. (A second reason stood here until 2026-12-23, that no valid input reaches the listener because --experimental_async_execution is refused; it fell with that row's reason, docs/reviews/2026-12-23-engine-exec-59.md R-1.) | The meter is ported with minActiveAction = maxActiveAction = --jobs, where Java's meter behaves as a Semaphore of --jobs permits (ActionConcurrencyMeter.java:71-72), and handleNotification is a skip line. Today a meter with min < max is unreachable! in ActionConcurrencyMeter::new; the port of --experimental_async_execution removes that arm and runs such a meter without a listener, where Java's meter with no notification yet admits minActiveAction actions and no more (acquireUninterruptibly, :135-164: maxTotalActionSinceLastGc stays 0). | crates/blaze_sky_exec/src/action_concurrency_meter.rs (the skip line above the struct; ActionConcurrencyMeter::new) |
| 2026-12-13 | A `StarlarkSemantics` value stored under a key that no option declares: `ConsistencyTest.canGetBuilderFromInstance` (src/test/java/com/google/devtools/build/lib/packages/semantics/ConsistencyTest.java:112), `DEFAULT.toBuilder().setBool("-test", true)` (net/starlark/java/eval/StarlarkSemantics.java:163 `Builder.setBool`, :74 `getBool`) | No Bazel code reaches it. Java keeps the semantics as a map from any string key; `blaze_starlark::StarlarkSemantics` is a typed struct with one field per declared key (the interpreter is starlark-rust by the user's decision). Every `StarlarkSemantics` `setBool` caller under src/main/java at the pin passes a declared constant: `BuildLanguageOptions.java:893-993` (55 calls, none with a string literal) and `bzlmod/FactsAdapter.java:41`; `BuildLanguageInfoItem.java:178` is a proto builder. No `getBool("literal")` exists. Greps re-run by root 2026-12-13. Not covered by this row: the typed key set by `PathMapper.java:72` (`PathMapperConstants.SEMANTICS_KEY`), a separate question. | Reading an undeclared key is ported and gives the prefix's default as Java does (`blaze_starlark` `semantics.rs` `get_bool_key`, `get_generic`); storing one cannot be expressed. The test stays `#[ignore]` citing this row. | `crates/blaze_optdefs/src/command/build_language_options.rs` `can_get_builder_from_instance` |
| 2026-12-13 | A connectivity status other than OK in `BuildEventServiceModule`: the three non-OK branches (buildeventservice/BuildEventServiceModule.java:242-247 `waitForPreviousInvocation`, :365-367 `beforeCommand`, :764-769 `createBesTransport`) and `BazelBuildEventServiceModuleTest.testConnectivityFailureDisablesBesStreaming` (test :271) | Another product's module. `BuildEventServiceModule.java:342-345` takes the first module that implements `ConnectivityStatusProvider`; under src/main/java the only implementor is `network/NoOpConnectivityModule.java:23` (registered `bazel/Bazel.java:79`), whose `getStatus` (:26) always returns OK. The test reaches the branches only through its own `FailingConnectivityStatusProvider` (test :272-281). Greps re-run by root 2026-12-13. | The always-OK answer is folded in: no status check, the three branches and their two warning texts are absent (`blaze_runtime` `bazel_modules.rs:1948-1955` PORT note; `commands/bep.rs:1473`, :1663-1666; `blaze_bes` `module.rs:372`). The test stays `#[ignore]` citing this row. | `crates/blaze_runtime/src/commands/bep.rs` (the test at :3930), `crates/blaze_bes/src/module.rs:372` |
| 2026-12-13 | `BlazeService` as an options supplier: `BlazeRuntime.getOptionsSuppliers` concatenating services after modules (runtime/BlazeRuntime.java:578-579), the `BlazeService` interface (runtime/BlazeService.java:31), and `BlazeRuntimeTest.returnsBothModulesAndServicesAsOptionsSuppliers` (test :339) | Another product's extension point. `bazel/Bazel.java:106` sets `BAZEL_SERVICES = ImmutableList.of()` and passes it to `BlazeRuntime.main` (:110); under src/main/java no class implements or instantiates `BlazeService`. The test makes its own anonymous service (test :341). Greps re-run by root 2026-12-13. | The options suppliers are the modules, as in every Bazel run; services are skipped with a PORT note (`blaze_runtime` `bazel_modules.rs:63-64`). The test stays `#[ignore]` citing this row. | `crates/blaze_runtime/src/runtime.rs` (the test at :1658) |
| 2026-12-13 | A `PackageOverheadEstimator` other than the no-op: `BlazeModule.getPackageOverheadEstimator` (runtime/BlazeModule.java:428, returns null), the choice in `BlazeRuntime` (runtime/BlazeRuntime.java:1899-1909), and `PackageFunctionTest.testPackageOverheadPassedToValidationLogic` (src/test/java/com/google/devtools/build/lib/skyframe/PackageFunctionTest.java:428, with its Mockito mock at :132/:188) | Another product's extension point. Under src/main/java nothing implements `PackageOverheadEstimator` and no module overrides `getPackageOverheadEstimator`, so the runtime always falls back to `NOOP_ESTIMATOR` (packages/PackageOverheadEstimator.java:28, `OptionalLong.empty()`). The test gets a non-empty overhead only from its own mock. Greps re-run by root 2026-12-13. | The estimator is skipped as default-only (`blaze_runtime` `module.rs:59` PORT note); a package's overhead is always empty, as in every Bazel run. The test stays ignored citing this row. | `crates/blaze_sky_loading/src/tests/package_function_test.rs:2335` |
| 2026-12-13 | `JavaStarlarkCommon.printableType` given a native `JavaInfo`: `JavaStarlarkApiTest.testNativeJavaInfoPrintableType_isJavaInfo` (src/test/java/com/google/devtools/build/lib/rules/java/JavaStarlarkApiTest.java:1929), which passes `JavaInfo.EMPTY_JAVA_INFO_FOR_TESTING` to the `NativeInfo` arm (rules/java/JavaStarlarkCommon.java:376) | No product input. The only class `JavaInfo` at the pin is the test class src/test/java/.../rules/java/JavaInfo.java (:63 `extends NativeInfo`, `getProvider()` :273); src/main/java has none, since `JavaInfo` is Starlark-defined (rules_java) and takes the first arm. `printableType`'s only caller is `checkProviderInstances` (:364), which gets Starlark values. Checked by root 2026-12-13 (file listing and grep). | The `NativeInfo` arm itself is ported (`blaze_rules` `java/java_starlark_common.rs:265-268`, the builtin key's name). The test-side `JavaInfo` in `blaze_sky_top/src/testing/java/` is a plain Rust value, not a Starlark value; no value type is made for this one test. The test stays `#[ignore]` citing this row. | `crates/blaze_sky_top/src/tests/java_starlark_api_test.rs` `test_native_java_info_printable_type_is_java_info` |
| 2026-12-13 | `ProgressInputStream` given a locale other than the root locale (`ProgressInputStreamTest.bufferReadsAfterIntervalInGermany_usesPeriodAsSeparator`) | the class formats its byte count with the `Locale` it is given (`ProgressInputStream.java:145`, `%,d`); its only caller passes the JVM's default (`HttpDownloader.java:58`, `:292`), and Bazel's client always starts the server in the root locale (`src/main/cpp/blaze.cc:436-438`, `-Duser.country= -Duser.language= -Duser.variant=`), whatever the user's environment says. Another locale would need the JDK's locale data and can be given only by the Java test | formats with `,` as the grouping separator, which is the root locale's; the function takes no locale | `crates/blaze_repo_fetch/tests/progress_input_stream_test.rs` `buffer_reads_after_interval_in_germany_uses_period_as_separator` (ignored, cites this row) |
| 2026-12-13 | the client's `blaze_util::ReadFile(path, void* data, size_t size)` overloads (`FileTest.TestReadFileIntoBuffer`, `src/test/cpp/util/file_test.cc:93`) | no caller in Bazel: every `ReadFile(` call in `src/main/cpp` outside `util/` passes a `std::string*` (`archive_utils.cc:151`, `blaze.cc:848`, `:1106`, `:1426`, `:1764`, `blaze_util_linux.cc:166`, `:220`, `rc_file.cc:263`); inside `util/` the `void*` overloads are only declared, defined and forwarded (`file_platform.h:96-97`, `file_posix.cc:290-300`). The overload exists only for its own test | not written; the `std::string*` forms are ported | `crates/blaze_client/tests/util_test.rs` `test_read_file_into_buffer` (ignored, cites this row) |
| 2026-12-13 | the `stack_trace` entries of each cause in a crash's failure detail (`CrashFailureDetails.getThrowable`, `CrashFailureDetails.java:117`, `:127-132`: `StackTraceElement.toString()` of the deepest frames; `failure_details.proto` `Throwable.stack_trace`) | the entries are Java stack trace elements (`<class>.<method>(<file>:<line>)`); Blaze's crashes are Rust panics, and a Rust backtrace has no such form. The file is written for outside tools (`--failure_detail_out`, default `<output_base>/failure_detail.rawproto`; the client only passes the flag, `src/main/cpp/blaze.cc:524-527`); Bazel's client never reads it and prints the response's failure detail only under `--client_debug` (`blaze.cc:2198-2200`) | `stack_trace` is left empty; `throwable_class` and `message` of each cause are filled as Java fills them (server thread's comparison of the option-converter crash: every other field equal, 25 entries on the oracle, 0 on Blaze). Not covered by this row: the number of causes and the joined top message of a crash with a cause chain, where Blaze differs today and is being fixed | `crates/blaze_runtime/src/bugreport.rs`, the PORT note at `CrashFailureDetails.forThrowable` |
| 2026-12-13 | JDK networking paths selected only by a JVM system property: `ntlm.version` = `LM`, `NTLM`, `LM/NTLM` or `NTLM2` (NTLMv1, which needs DES; `com/sun/security/ntlm/NTLM.java:65`, JDK 25.0.1); `http.auth.digest.reEnabledAlgorithms` (MD5 and SHA-1 for proxy Digest; `DigestAuthentication.java:646`, `:663`) | each can be set only as a system property of the server's JVM (`--host_jvm_args=-D…`, `JAVA_TOOL_OPTIONS`, `JDK_JAVA_OPTIONS`); Blaze's server is not a JVM and takes none of them (`crates/blaze/src/main.rs`, the PORT note at `server_args`), and Bazel itself never sets them (no occurrence of any of the three names, nor of `http.auth.ntlm.domain` or `jdk.ntlm.cache`, in the pinned source: root's grep over `*.java`, `*.cc`, `*.h`, `*.sh`, `*.bzl`). The ruling falls if `-D` forwarding into the downloader's property table is ever added | the JDK defaults are what is ported and recorded: LMv2/NTLMv2, Digest with MD5 and SHA-1 disabled, SOCKS5; `http.auth.ntlm.domain` and `jdk.ntlm.cache` always have their defaults (empty domain, cache on). The two sites fail loudly if a test sets the property. Corrected 2026-12-13 14:50: `socksProxyVersion=4` stood in this row and is taken out; SOCKS4 is ported whole, the unresolved target name included (`SocksSocketImpl.java:335`, the same `UnknownHostException` with an empty message as `:354`), and tested through the test's property seam | `crates/blaze_repo_fetch/src/downloader/jdk_http_auth.rs` (`ntlm_version`, `message_digest`); proposal in `~/.cache/blaze/work/remote-9/not-applicable.tsv` |
| 2026-12-13 | The JVM's line for an uncaught exception of a shutdown hook's thread when no default handler is set: the name of the unnamed hook thread (`new Thread(runnable)` at SingleplexWorker.java:155, WorkerMultiplexer.java:220, VirtualCgroup.java:94, ShutdownHooks.java:34; named by java/lang/Thread.java:711/:1067 from a JVM-wide counter, JDK 25.0.2) and the stack trace after it (java/lang/ThreadGroup.java:578-579) | The JVM's counter also counts every other unnamed thread the JVM and Bazel made before the hook's thread, which Blaze does not make, so the number cannot be reproduced. A Rust panic has no Java stack frames. In the product the line is not printed at all: every entry point installs the default handler before a command runs (BlazeRuntime.java:1611; blaze_runtime runtime.rs:391, :635, :810), so only tests reach it (root, 2026-12-13). | Prints `Exception in thread "Thread-<n>" <message>`: the JVM's first line, where n comes from one process-wide counter from 0 (a port of Thread.ThreadNumbering) drawn when the hook is registered, so it is smaller than the JVM's number; the stack frames are not printed. | crates/blaze_exec/src/worker/shutdown_hooks.rs (gen_thread_name, add_shutdown_hook, report_hook_panic_in, uncaught_exception_line) |
| 2026-12-22 | `SkyFunction.Environment.registerDependencies` (`SkyFunction.java:392`; body `SkyFunctionEnvironment.java:1041`) | corrected 2026-12-22 after the engine review's finding A-2 (the first text said "dead at the pin, no call in `src/`", which was untrue). The method has one call at the pin, as a method reference: `lib/skyframe/BzlLoadFunction.java:307` (`inliningState.recordingEnv.getDelegate()::registerDependencies`, in `computeInlineCachedData`), inside bzl inlining. Bzl inlining is switched on only through `BzlLoadFunction.createForInlining` (`:182`), which has no caller under `src/main` at the pin; its one caller is the test base class `src/test/java/.../lib/analysis/util/BuildViewTestCase.java:388`, for the inlining variants of `BuiltinsInjectionTest` and `StarlarkIntegrationTest`. So the product at the pin never reaches the method, and Java tests do. The other bodies forward to a delegate (`ProgressEventSuppressingEnvironment.java:118`, `StateInformingSkyFunctionEnvironment.java:151`, `RecordingSkyFunctionEnvironment.java:171`, `WorkerSkyFunctionEnvironment.java:149`) or belong to the test base class `AbstractSkyFunctionEnvironmentForTesting.java:74` | Blaze does not port bzl inlining (the row below), so its `Environment` has no such method. Whoever ports bzl inlining ports this method with it | `crates/blaze_skyframe/src/environment.rs` (PORT skipped line) |
| 2026-12-22 | bzl inlining: `BzlLoadFunction.createForInlining` (`lib/skyframe/BzlLoadFunction.java:182`) and the paths it switches on (`computeInline` `:272`, `computeInlineCachedData` `:288`, `InliningState`, `CachedBzlLoadData`, `PackageFunction.computeBzlLoadsWithInlining`; with them `RecordingSkyFunctionEnvironment` and `SkyFunction.Environment.registerDependencies`) | no caller under `src/main` at the pin: Bazel's product always makes the function with `BzlLoadFunction.create` (`:141`), and `PackageFunction` takes the inlining function as null (`SkyframeExecutor.getBzlLoadFunctionForInliningPackageAndWorkspaceNodes`, `SkyframeExecutor.java:1009`, returns null and nothing at the pin overrides it; read at `PackageFunction.java:487`, `:719`). The one caller of `createForInlining` is the test base class `BuildViewTestCase.java:388`, for the inlining variants of `BuiltinsInjectionTest` and `StarlarkIntegrationTest`. Code the product cannot reach (the user's decision of 2026-12-03) | not written; the inlining variants of those two test classes are not applicable. Bzl loading always goes through Skyframe nodes, as in Bazel's product | `crates/blaze_skyframe/src/environment.rs` (the `RecordingSkyFunctionEnvironment` skip line) |
| 2026-12-22 | `CrashFailureDetailsTest.causeCycle` (`src/test/java/com/google/devtools/build/lib/util/CrashFailureDetailsTest.java:113`): a throwable whose cause chain loops back to itself | a cycle needs the identity of a JVM throwable; Blaze reads a crash's cause chain from the crash text (`crash_causes`), where each cause is a new entry, so no cycle can exist | nothing: the test stays `#[ignore]` as not applicable (jvm) | `crates/blaze_runtime/src/bugreport.rs:1453` |
| 2026-12-22 | `ZipDecompressorTest.testDecompressWithStripComponents` (`src/test/java/com/google/devtools/build/lib/bazel/repository/decompressor/ZipDecompressorTest.java:77`), one assertion: `isSameFile(regularFile, absoluteSymbolicLinkFile)` (`TestArchiveDescriptor.java:126`) | the link's target is not stripped (`StripPrefixedPath.maybeDeprefixSymlink`), so it names `out/root_folder/another_folder/regularFile` while the stripped file is `out/another_folder/regularFile`. Java passes only because every decompressor test class extracts into the one `TestUtils.tmpDir()/out`: `CompressedTarFunctionTest`'s strip test runs earlier and leaves `out/another_folder/regularFile` as a hard link to the unstripped file (the tar has a hard-link entry `root_folder/another_folder/regularFile` -> `root_folder/another_folder/regularFile`), and the zip extraction then writes into that same inode. The zip has no such entry. | the test runs; every other assertion of it runs (on the class's own earlier extraction, `prepopulate_shared_out_dir`), and this one is left out under a PORT line | `crates/blaze_repo_fetch/tests/decompressor_test.rs` (zip instance of `archive_tests!`, `assert_output_files_with`) |
| 2026-12-22 | the hash in `Object.toString` of a Starlark transition object (`str()` or `print()` of an `analysis_test_transition` or `transition`): the transition classes' `hashCode` over their settings, where a setting's value is a Depset, StructImpl, StarlarkInfoWithSchema, StarlarkProvider, SelectorList, StarlarkFunction, or a rule, aspect or attribute object | those classes compute a value hash in Java; for most of them the value itself ends in identity hashes (a Symbol's owner, a NestedSet), so the hex digits differ from run to run in Bazel too. Porting each `hashCode` exactly is recursive work for digits that are not stable (listed as a text difference, review finding T-2 and F-9 of 2026-12-22; the user's decision of 2026-12-22) | the identity hash for those classes (`PORT: java-identity-hash`); `RangeList.hashCode` (RangeList.java:128) and a nested transition's own hash are ported exactly; str, bool, int, float, list, tuple, dict, set, Label and None hash as in Java | `crates/blaze_config/src/transitions.rs` `starlark_java_hash_code` (the comment lists the classes with their Java lines) |
| 2026-12-22 | the text after `java.lang.NullPointerException: ` in the `InvalidProtocolBufferException` for a wrapper type (`Int32Value` and the eight others) parsed from the JSON text `null` (`JsonFormat.ParserImpl.mergeWrapper`; `Message.Builder.setField(field, null)` throws, and `ParserImpl.merge(String, Builder)` turns every `RuntimeException` into the exception with its message) | the rest of the message is the JVM's helpful-NullPointerException text (`Cannot invoke ... is null`), which names JVM internals of the protobuf library (listed as a text difference, review finding T-3 and F-9 of 2026-12-22) | the same exception with the same class prefix; after it Blaze's own words, `null for the value field of <type>`. The test compares the prefix for these two lines and counts them; the oracle's text stays in the expectation file | `crates/blaze_protos/build.rs` (the generated `merge` of the wrapper types, PORT line); `crates/blaze_protos/tests/json_parse_errors_test.rs` (`declared_npe_text == 2`) |
| 2026-12-22 | the Unicode version of `java.text.Normalizer` (NFC) in proxy Digest authentication with `charset=UTF-8` (`DigestAuthentication.encode`, DigestAuthentication.java:710-718, JDK 25.0.1; the JDK's ICU data are of Unicode 16.0) | Blaze normalises with the crate `unicode-normalization` 0.1.26, whose tables are of Unicode 18.0.0. Matching Unicode 16 exactly would need a table of the 68 code points whose NFC behaviour changed between 16 and 18 and code to keep them unchanged; the user's decision of 2026-12-22 (exact output is not the golden standard) makes that more machinery than the difference is worth (root, 2026-12-22) | NFC of `user:realm:` (and of the `-sess` A1 and the userhash string) with Unicode 18 tables; the password is not normalised, as in the JDK. The result equals the JDK's for every string without a character assigned or changed in Unicode 17 or 18; such a character occurs only in a Digest proxy's user name, realm or nonce. Probe (scripts/jdk-probe `nfc`, JDK 25.0.2): three ordinary strings equal, three examples of the difference in the test's comment. A test asserts the crate's `UNICODE_VERSION` is (18, 0, 0), so a crate update is seen | `crates/blaze_repo_fetch/src/downloader/jdk_http_auth.rs` `encode` (PORT note); tests `encode_with_utf8_hashes_the_nfc_form`, `nfc_tables_are_of_unicode_18`; recordings `http-407digestutf8-decomposed`, `http-407digestutf8-reorder` |
| 2026-12-22 | `Object.toString` of a Starlark value whose Java class has no `toString` of its own, and the `toString` of a class that has one which Blaze has not ported (the helper gives the repr for both; corrected after review finding F-8 of 2026-12-22), in three messages: `AllowedValueSet.getErrorReason` (`attribute.rs`), the repository rule implementation's debug print (`debug_print.rs`), and `repository_module.rs` | Java prints `<class name>@<identity hash>` (java/lang/Object.java:268, JDK 25.0.1); the hash differs from run to run and the class name is the JVM's | Blaze prints the value's Starlark repr. A text difference only (the user's decision of 2026-12-22: exact output is not the golden standard) | `blaze_packages::starlark_defs::attr_module::java_object_to_string` and its three callers |
| 2026-12-22 | funcref values in `repository_ctx.execute_wasm`: a funcref parameter other than null, or a funcref result, of the called function. Chicory 1.5.2 treats a funcref as the function's index, a long like every other value (InterpreterMachine.java:86 makes the frame from the long arguments, :134 pops the results as longs; lines from the javap line table) | engine limit: wasmi 1.1.0 makes a funcref only from a function of the store and gives no index for one. Reached only by a hand-made module | the call fails with `funcref values are not supported by Blaze's WebAssembly engine`, as the call's error result (`Error executing <fn>: ...`), the form in which Java reports any exception thrown while the function runs | `crates/blaze_repo_rules/src/starlark/wasm.rs` `apply` (`funcref_unsupported`) |
| 2026-12-22 | SIMD instructions in `repository_ctx.execute_wasm`. Chicory 1.5.2 runs modules with v128 values (two slots of the long array each) and fails the call when a SIMD instruction is executed: `Machine doesn't recognize Instruction AnnotatedInstruction{instruction=0x<offset>: <OPCODE> [operands], depth=..., ...}` | Blaze's engine (wasmi 1.1.0 with its `simd` feature) would run them; to fail as Bazel fails, Blaze scans the module's code for the first SIMD instruction | v128 arguments and results take two slots, as in Chicory. Three declared differences: (1) any SIMD instruction in the module's code fails the call before the module is instantiated, also one the call would never reach; (2) the text is shorter, `Machine doesn't recognize Instruction 0x<offset>: <wasmparser operator name>`, with Chicory's offset and without operands, depth or labels; (3) a `v128.const` in a constant expression (a global's initializer) is not checked | `crates/blaze_repo_rules/src/starlark/wasm.rs` `first_simd_instruction`, `simd_unsupported`, `run` |
| 2026-12-04 | `RxUtils.toTransferResult` and `RxUtils.mergeBulkTransfer` with a transfer that fails with a `Throwable` that is neither an `IOException`, an `InterruptedException` nor a `CancellationException` (RxUtils.java:95-96: passed on downstream unchanged, and `mergeBulkTransfer` cancels the other transfers); tests `RxUtilsTest.toTransferResult_onOtherError_propagateError` and `mergeBulkTransfer_onOtherError_cancelOtherTransfers`, which use `new Exception(...)` | In the product such a failure is an unchecked exception: a bug. gRPC's `StatusRuntimeException` never reaches a transfer as itself, because the cache clients wrap it in an `IOException` first (GrpcCacheClient.java:246, :282, :380, :443, :493; ByteStreamUploader.java:113). A Blaze transfer is an `io::Result<()>`, and Blaze's `StatusRuntimeException` is only ever the cause inside an `io::Error`, as in Java, so a transfer has no way to fail with another type | A bug is a panic. A panic in one transfer unwinds out of `merge_bulk_transfer`, which drops the `FuturesUnordered` holding the others; dropping them cancels them. That is the closest thing to Java's propagate-and-cancel. Interruption is carried as `errors::interrupted()` and gives `TransferResult::Interrupted`, as in Java (tested by `merge_bulk_transfer_on_interruption_cancel_other_transfers`) | `crates/blaze_remote/src/util/rx_utils.rs` (`to_transfer_result`, `merge_bulk_transfer`); tests `crates/blaze_remote/tests/rx_utils_test.rs` `to_transfer_result_on_other_error_propagate_error`, `merge_bulk_transfer_on_other_error_cancel_other_transfers` |
| 2026-12-04 | `InputStream.available()` of the downloader's stream wrappers: `RetryingInputStream.available` (RetryingInputStream.java:88) and `ProgressInputStream.available` (ProgressInputStream.java:123), which only call the wrapped stream; tests `RetryingInputStreamTest.available_callsDelegate` and `ProgressInputStreamTest.available_callsDelegate` | `available()` belongs to `java.io.InputStream`, and Blaze's streams are `std::io::Read`, which has nothing like it. No code in the pinned source calls `available()` on a download stream: in `bazel/repository` the only occurrences are five methods that pass the call to the wrapped stream (CheckContentLengthInputStream.java:59, InterruptibleInputStream.java:57, RetryingInputStream.java:88, HashInputStream.java:72, ProgressInputStream.java:123). So the method has no effect visible in a command | No `available()` and no caller of it. Reads go through `Read::read`, which the wrappers forward as Java's `read` methods do (ported and tested in the same test files) | `crates/blaze_repo_fetch/src/downloader/retrying_input_stream.rs`, `progress_input_stream.rs` (server-5's files); tests `crates/blaze_repo_fetch/tests/retrying_input_stream_test.rs` `available_calls_delegate`, `progress_input_stream_test.rs` `available_calls_delegate` |
| 2026-12-12 | `HighWaterMarkLimiter`'s full-GC branch (`--skyframe_high_water_mark_full_gc_drops_per_invocation`); test `HighWaterMarkLimiterTest.testHandle_minorUnlimitedFullLimit` | Java's limiter reacts to the JVM's GC events, and a process without a collector has no full-GC event to count (decisions, 2026-12-12 17:08, ruling on F-3) | Blaze's limiter triggers on resident memory against `MemTotal` or the cgroup limit; the threshold option and the minor-GC budget are used as in Java, the full-GC budget has no effect | `crates/blaze_sky_top/src/high_water_mark_limiter.rs` (the ignored test `test_handle_minor_unlimited_full_limit`) |
| 2026-12-22 | `java.util.Scanner` with a regex delimiter: the Scanner part of JDK 25.0.2 `RegExTest.grapheme` (test/jdk/java/util/regex/RegExTest.java; `new Scanner(src).useDelimiter("\\b{g}")`, each token checked with `\X`); 1 test | corrected 2026-12-22 after the review finding F-1 (`docs/reviews/2026-12-22-site-removals.md`; the first text said that no Bazel code uses a `Scanner` with a regex delimiter and named three uses, which was untrue). Bazel uses `java.util.Scanner` at five places at the pin. Four read whitespace-separated tokens with no delimiter set: sandbox/cgroups/VirtualCgroup.java:171 (`cgroup.controllers`), sandbox/cgroups/controller/v2/UnifiedController.java:41 `getChild`, UnifiedCpu.java:44 `setCpus` and :54 `getCpus` (`cpu.max`). One sets a regex delimiter: util/io/MessageInputStreamWrapper.java:70 `JsonInputStreamWrapper`, with the fixed pattern `(?<=\n\})(?=\{\n)` declared at :64. Blaze ports each use inline where it is used, not as a `Scanner` class: the cgroup reads as token reads (`crates/blaze_exec/src/sandbox/cgroups/controller.rs`), the JSON wrapper as a split at that one delimiter (`crates/blaze_exec/src/exec/io/message_input_stream_wrapper.rs:160`). The JDK test's Scanner part uses the delimiter `\b{g}` (grapheme boundaries), which none of the five uses sets; the regex port (`blaze_util::java_regex`) ports `Pattern` and `Matcher`, and a general `Scanner` class would be ported for this one test only (ruled again by root on the corrected facts, 2026-12-22) | No test. The stub `grapheme_scanner` is removed (amendment of 2026-12-22: its body could only stay empty) and is counted here. The grapheme behaviour the part checks (`\b{g}` boundaries and `\X`) is tested through `Matcher` by the ported `grapheme` part (1) and `grapheme_sanity` | `crates/blaze_util/src/java_regex/engine/regex_test_10.rs` (a comment at the removed stub names this row) |
| 2026-12-22 | `ActionOutputDirectoryHelper.knownDirectories`, `--directory_creation_cache` (a Caffeine spec, default `maximumSize=100000`): the keys `expireAfterWrite`, `expireAfterAccess`, `weakKeys`, `weakValues`, `softValues` and `recordStats`, and Caffeine's choice of the entry to evict | the cache only remembers which output directories are known to exist; an entry missing from it makes a later action look at the directory again and changes no output. An entry that Blaze keeps where Caffeine would have dropped it skips that second look, which matters only if a known directory is removed without `invalidateTreeArtifactDirectoryCreation`, a case Bazel's default spec (no expiry) is open to as well. Expiry by time, weak and soft references and statistics exist to bound a JVM's memory or to be read by code that Bazel does not have (nothing reads the statistics), and Caffeine's W-TinyLFU eviction order is an internal of that library | the flag is read for every command. `maximumSize` bounds the map (`maximumSize=0` keeps nothing), dropping the least recently used entry, at once (the shared `BoundedCache` since 2026-12-23; see the section on which entry leaves a full bounded cache). The three specs Bazel crashes on crash Blaze the same way, exit 37, at the same point of the command (`initialCapacity=…`: `initial capacity was already set to …`; `maximumWeight=…`: `maximumWeight requires weigher`; `refreshAfterWrite=…`: `refreshAfterWrite requires a LoadingCache`; oracle records of 2026-12-22, compared on both sides for `maximumWeight=10`). The other keys are accepted and keep entries that Caffeine could drop | `crates/blaze_exec/src/actions/action_output_directory_helper.rs` (`known_directories`, `from_spec`) |
| 2026-12-23 | `Command.processInput`'s FINER log line (Command.java:418) | its text is the input stream's `Object.toString`, a class name and the JVM's identity hash of the object; a Rust reader has neither, and any text put there would be invented | no log line at that point; the five other log lines of `Command` and the one of `Consumers` are ported | `crates/blaze_shell/src/command.rs:304` (`PORT: skipped`) |
| 2026-12-23 | the system monitors of `lib/platform` (14 files): the modules `SystemThermalModule`, `SystemLoadAdvisoryModule`, `SystemCPUSpeedModule`, `SystemMemoryPressureModule`, `SystemDiskSpaceModule`, the singleton `SystemMemoryPressureMonitor`, the events `SystemThermalEvent`, `SystemLoadAdvisoryEvent`, `SystemCPUSpeedEvent`, `SystemMemoryPressureEvent`, `SystemDiskSpaceEvent`, `SystemSuspensionEvent`, and the hooks of the two registered modules `SleepPreventionModule` and `SystemSuspensionModule` | another operating system. Bazel's module list names only `SleepPreventionModule` and `SystemSuspensionModule` of this package (`Bazel.java:54-55`); the five other modules are named outside the package only by `unix_jni.cc`, BUILD files and their own tests. On Linux the native side of every monitor is empty (`unix_jni_linux.cc:78-131`: sleep prevention returns -1, no monitor starts, no callback is ever made, the memory pressure is always normal), so no event of these classes is posted and no line logged. The monitor's one user, `ServerWatcherRunnable.MemoryPressureLowMemoryChecker` (ServerWatcherRunnable.java:95-100), is chosen only on a system other than Linux (:56-61) | nothing at these points, as Bazel on Linux: the two registered modules are in the module list with no hooks, and the server watcher always uses the `/proc/meminfo` checker | `crates/blaze_runtime/src/bazel_modules.rs` (`SleepPreventionModule`, `SystemSuspensionModule`, both `PORT: skipped`); `crates/blaze_server/src/server_watcher_runnable.rs:54` |
| 2026-12-23 | the allocation tracker and the object traversers (10 files): `AllocationTracker`, `AllocationTrackerInstaller`, `AllocationTrackerModule`, `CurrentRuleTracker` (`lib/profiler/memory`); `ObjectGraphTraverser`, `MemoryAccountant`, `ShallowObjectSizeComputer` (`lib/util`); `BuildObjectTraverser`, `CollectionObjectTraverser` (`lib/buildtool`); `GarbageCollectionMetricsUtils` (`lib/metrics`) | JVM machinery (the user's ruling of 2026-12-03); this row names the classes behind behaviours ruled before. The tracker samples JVM allocations and exists only when the server runs with the allocation instrumenter's Java agent (AllocationTrackerModule.java:73-84; `CurrentRuleTracker` does nothing unless that module enabled it, CurrentRuleTracker.java:39-65). The traversers walk JVM objects by reflection and sum their sizes for the Skyframe memory dump. `GarbageCollectionMetricsUtils` reads the JVM's garbage-collection notification | what Bazel does without the Java agent: `dump --rules` prints no BYTES and EACH columns, `dump --skylark_memory` fails with Bazel's `Cannot dump Starlark heap without running in memory tracking mode` error; the memory dumps as in the section of 2026-12-12 below and the row of `--experimental_skyframe_memory_dump`; the GC notification as in the row of 2026-12-04 (`MemoryProfiler`, `GarbageCollectionMetrics`) | `crates/blaze_runtime/src/bazel_modules.rs` (`AllocationTrackerModule`, `PORT: skipped`); `crates/blaze_runtime/src/commands/dump.rs:159`, `:578`, `:681`; `crates/blaze_analysis/src/rule/configured_target_factory.rs:258`; `crates/blaze_sky_analysis/src/aspect_function.rs:809`; `crates/blaze_sky_top/src/build_tool.rs:1583` |
| 2026-12-23 | helpers of Bazel's own Java tests that live under `src/main/java` (23 files): the 14 classes of `lib/skyframe/serialization/testutils`; `BazelPackageLoaderTester` (`lib/skyframe/packages/testing`), `PackageFactoryBuilderWithSkyframeForTesting` (`lib/skyframe/packages`), `BuilderFactoryForTesting` (`lib/packages`); `FakeOptions`, `DirectoryListingHelper` (`lib/testing/common`), `SpiedFileSystem` (`lib/testing/vfs`); `ConverterTester`, `ConverterTesterMap`, `OptionsTester` (`common/options/testing`) | not part of the Bazel binary: at the pin each is named outside its own file only by BUILD files, by another class of this row, or under `src/test` (root's grep of 2026-12-23 over `src/main/java`). The serialization helpers belong to remote analysis caching (out of scope, ruling of 2026-11-19); the two package-loader helpers to the standalone package loader (category `package-loader` below); `SpiedFileSystem` exists to make a Mockito spy | nothing: no code of the port stands for them. A ported test builds its fixture in Rust where the Java test used one of these; a Java test that only tests such a helper has its row among the tests below or is outside the test map (its production class is not ported) | none |
| 2026-12-23 | `RunCommandLine.WindowsFormatter` (`RunCommandLine.java:248`, its three methods) | needs a Windows host: `RunCommandLine.formatter` (`RunCommandLine.java:158`) chooses it only when the running system is Windows | `formatter()` returns the Linux formatter; the four tests of the Windows formatter in `RunCommandLineTest` are marked not applicable (`windows`) | `crates/blaze_runtime/src/commands/run.rs:1735` (PORT note) |
| 2026-12-23 | pooled weak interning in the in-memory graph: `InMemoryGraphImpl.SkyKeyPool.getOrWeakIntern`, `InMemoryGraphImpl.LabelPool.getOrWeakIntern`, `getLabelFromInMemoryNodeEntry`, `weakInternSkyKey`, `weakInternPackageTargetsLabels`, `cleanupInterningPools` (`InMemoryGraphImpl.java:129-146`, `:271-290`, `:322-390`; the clean-up is called at `SkyframeExecutor.java:1187`) | a JVM memory measure (the user's ruling of 2026-12-03, as for the `jvm` test category below, which names interning): the pools make equal keys and labels one object so that the heap holds each once. No output of a command depends on which instance a key is | Blaze does not intern keys: the graph stores each key as it comes, and `remove` and the evaluator's reset re-intern nothing | `crates/blaze_skyframe/src/in_memory_graph.rs:791` and `:849` (PORT notes); the two `InMemoryGraphTest` tests of the pools are rows of the table of single tests below |
| 2026-12-23 | `DependencySet.WindowsPath` (`lib/util/DependencySet.java:255`; `translateWindowsPath`, `removeWorkspace`) | needs a Windows host: its one user, `DependencySet.java:108-111`, returns the path unchanged unless the running system is Windows | the path is returned unchanged, as Java does on Linux | the `.d` file reader of `crates/blaze_util` (query-6's survey of 2026-12-23, verdict DEAD) |
| 2026-12-23 | three helpers of Skyframe value serialization outside the serialization packages: `ArtifactRoot.createForSerialization` and `getRootForSerialization` (`ArtifactRoot.java:169`, `:267`), `FileArtifactValue.ResolvedSymlinkArtifactValueCodec` (`FileArtifactValue.java:1093`), `CcToolchainFeatures.FeatureConfiguration.createForSerialization` (`CcToolchainFeatures.java:869`) | they exist for the codecs of remote analysis caching (out of scope, the ruling of 2026-11-19 and the row of 2026-12-04 above); this row names them because they sit in classes that are otherwise ported | not ported; the classes around them are | `crates/blaze_actions`, `crates/blaze_cc_features` (query-6's survey of 2026-12-23, verdict OUT) |
| 2026-12-23 | Guava `Futures.getDone` on a future that is not done: the `IllegalStateException` message ends with the future's `AbstractFuture.toString()` | a Rust future has no counterpart of Guava's `toString()` (its state and listener description); the message is reached only when a caller breaks `getDone`'s contract, and every caller in Blaze calls it after the future is done: `task_deduplicator.rs:245` runs in the listener added to the delegate (`:236`), which runs once the delegate is done (Java: TaskDeduplicator.java:183, the same listener); `listenable_future.rs:189` runs only after `future.is_done()` at `:185`; `listenable_future.rs:213` runs in the listener added to that future at `:211` | the panic `IllegalStateException: Future was expected to be done: not done` (the tail `: not done` stands for the `toString()`), seen only on a bug of a `ListenableFuture` implementation in Blaze | `crates/blaze_remote/src/util/listenable_future.rs:78` (`get_done`) |
| 2026-12-23 | `SkyframeExecutor.TransitiveActionLookupKeysCollector.VisitActionLookupKey.compute`: the catches of an `InterruptedException` from `walkableGraph.getValue` (SkyframeExecutor.java:4331-4333) and from `walkableGraph.getDirectDeps` (:4343-4345) | unreachable on the in-memory graph Blaze ports: `DelegatingWalkableGraph.getValue` and `getDirectDeps` (DelegatingWalkableGraph.java:36-46, :123) read `InMemoryGraphImpl.get` (InMemoryGraphImpl.java:150) and `AbstractInMemoryNodeEntry.getValue` (AbstractInMemoryNodeEntry.java:124), neither of which throws; the `throws InterruptedException` comes only from the interface. Blaze's one read, `WalkableGraph::visit_value_and_direct_deps` (blaze_skyframe walkable_graph.rs:51, :127), has no interrupt | nothing to port: a comment at the visit call names the two catches and these lines. The interruptible wait of `collect` (:4300) and the catch of :4302-4303 are ported in the same function | `crates/blaze_sky_top/src/skyframe_build_view.rs` (`transitive_action_lookup_keys_collect`, the comment above the sequential visit) |
| 2026-12-23 | `CrashContext.withoutBugReport` (`CrashContext.java:90`) | no caller at the pin: a bare-name grep over `src/` and `tools/` finds its declaration only, so `shouldSendBugReport` (`CrashContext.java:137`) is always true | `CrashContext` keeps no `sendBugReport` flag; its `toString` prints `sendBugReport=true`, and `handleCrash` sends the report wherever Java would with the flag true (`BugReport.java:307`) | `crates/blaze_runtime/src/bugreport.rs:420` (and `:575`) |
| 2026-12-23 | the JDK process reaper's effect on a dead worker's stdin (`SingleplexWorker.java:193`, `putRequest`) | which failure Java reports depends on whether the JDK's reaper thread ran before the write; both were seen on the oracle (review exec-2, S3), so there is no fixed text to match | the write meets the closed pipe and fails with the pipe's own error | `crates/blaze_exec/src/worker/singleplex_worker.rs:595` |
| 2026-12-23 | JavaBuilder's `JavacOptions` (`src/java_tools/buildjar/java/com/google/devtools/build/buildjar/javac/JavacOptions.java`), the normalizer of buildjar `OptionsParser`'s two-argument constructor (`OptionsParser.java:117`) | part of JavaBuilder, a separate tool; Bazel's tests build the parser only with the one-argument constructor (`JavaCompileActionTestHelper.java:123`), which passes no normalizer | the normalizer type has no values; `get_javac_opts` returns the options as parsed | `crates/blaze_sky_top/src/testing/java/buildjar_options_parser.rs:99` |
| 2026-12-23 | `QueryExpressionContext.extraGlobalDeps` (`QueryExpressionContext.java:77`) and its readers in SkyQuery and the parallel visitors (`SkyQueryEnvironment.java:518-528`, `ParallelSkyQueryUtils.java:70`, the DTC and rdeps visitors) | always empty at the pin: the base method returns an empty multimap and no class overrides it (a bare-name grep over `src/main/java` finds the one declaration; no class extends `QueryExpressionContext`) | the readers add no extra edges; the method is not on Blaze's context | `crates/blaze_query_engine/src/query_expression_context.rs`, `crates/blaze_query/src/sky_query/` |
| 2026-12-23 | `ResolvedTargets.concurrentBuilder` (`cmdline/ResolvedTargets.java:89`) | no caller at the pin: a bare-name grep over `src/` finds its declaration only | `builder()` only | `crates/blaze_cmdline/src/resolved_targets.rs` |
| 2026-12-23 | `--host_jvm_args=-Djavax.net.ssl.trustStore…` (`trustStore`, `trustStorePassword`, `trustStoreType`, `trustStoreProvider`) and `-Djavax.net.ssl.keyStore…` (the same four), the JVM's TLS system properties | They configure the JVM's own TLS stack (JSSE). The store is a password-protected JKS or PKCS12 file read by the JDK's KeyStore providers, and the default trust set is the embedded JDK's `lib/security/cacerts`. Blaze has no JVM and no JSSE. Its downloads and gRPC use rustls with the webpki-roots set (docs/decisions.md 2026-11-18, TLS trust). What a Bazel user gets from these properties (trusting a private CA, presenting a client key) has no Blaze option; that gap is on the user's list (review `docs/reviews/2026-12-23-runtime-remote-59.md`, F3) | The client refuses the startup option before any server starts, with exit 2 (BAD_ARGV): `blaze: not supported: --host_jvm_args=<property>: the JVM trust store and key store options (-Djavax.net.ssl.trustStore*, -Djavax.net.ssl.keyStore*) need a JVM key store, and Blaze has no JVM. Blaze would silently ignore the option.` The property's value is never printed. Every other `--host_jvm_args` value is accepted; the server reads `-Djava.util.logging.config.file` and `-DBAZEL_TRACK_SOURCE_DIRECTORIES` from them and ignores the rest | `crates/blaze_client/src/startup_options.rs` (`unsupported_host_jvm_arg_error`), `crates/blaze_client/src/blaze.rs` (the exit) |
| 2026-12-23 | `BuildTool.buildTargets`: exclusive tests forced to run in parallel (BuildTool.java:522-539: the warning `<label> is tagged exclusive, but --test_strategy=<strategy> forces parallel test execution.`, `withExclusiveTestsAsParallelTests`, `withExclusiveIfLocalTestsAsParallelTests`) | Dead at the pin. It runs only when `TestActionContext.forceExclusiveTestsInParallel()` or `forceExclusiveIfLocalTestsInParallel()` is true, and the only definitions under `src/main/java` are the interface defaults returning false (TestActionContext.java:96, :107; root's bare-name grep of 2026-12-23). The other hits forward the same call: the Skymeld wrapper at BuildTool.java:636-644 and the readers at SkyframeBuildView.java:1142-1144, :1556-1558 | Nothing: exclusive and exclusive-if-local tests stay exclusive, as at the pin | `crates/blaze_runtime/src/commands/build.rs` (the PORT line near :1667) |
| 2026-12-24 | `MultisetSemaphore` as the package semaphore of SkyQuery and of target pattern resolution: `SkyQueryEnvironment.packageSemaphore` (`SkyQueryEnvironment.java:169`, made by `makeFreshPackageMultisetSemaphore` at :322-324), and the semaphores `PostAnalysisQueryEnvironment.java:196` and `TargetPatternFunction.java:72` hand to `RecursivePackageProviderBackedTargetPatternResolver` | always the unbounded one at the pin: those three are the only places that make one (`MultisetSemaphore.unbounded()`); `makeFreshPackageMultisetSemaphore` has no override and no class extends `SkyQueryEnvironment` (bare-name grep over `src/main/java`); `SkyframeTargetPatternEvaluator.java:304` passes `null`; `UnboundedMultisetSemaphore`'s `acquireAll` and `releaseAll` do nothing (`MultisetSemaphore.java:122-128`) | no semaphore: the readers (`getTargets`, the BUILD file lookup, the parallel visitors' `getPackageSemaphore`, the pattern resolver) acquire and release nothing | `crates/blaze_query/src/sky_query/sky_query_environment.rs` (module comment), `crates/blaze_util/src/concurrent.rs` (skip line) |

## The suite functions that go with this list

Twenty functions of Bazel's integration suite test such code and are counted apart
(`NOT_APPLICABLE` in `scripts/upstream-tests/categories.py`, each with its reason; audit in
docs/reviews/2026-12-04-audit-harness-c.md).

## Tests ruled not applicable (2026-12-04)

From the audit of ignored tests at `2e043e0` (docs/reviews/2026-12-04-audit-ignored-tests.md,
section 4, where every row is listed with its Java lines). Such a test keeps its Java name and
is marked `#[ignore = "not applicable (root, 2026-12-04, <category>): <reason>"]`; the count of
ignored tests leaves these rows out and gives their number beside it.
Amended 2026-12-22 (root, after the user's decision of that day that every `unported!(` and
`unimplemented!(` goes first): the test keeps its stub only where its body can be written. A
stub whose body could only be an `unimplemented!` call is removed; it stays counted in its row
here, and the row names it.

| Category | Tests | Why |
| --- | ---: | --- |
| `java-ignored` | 22 | Java does not run the test at the pin (`@Ignore`, `skipIfBazel`, a false `assumeTrue`), each checked in the Java. |
| `serialization` | 56 | Skyframe serialization, used only by remote analysis caching (out of scope, ruling of 2026-11-19; the last row of the table above). Five of them are the tests of `Target.reduceForSerialization`, whose one caller at the pin is `skyframe/RemoteConfiguredTargetValue.java:188` (the audit had them as product code; ruled at 06:54 on the configuration thread's evidence and root's grep). |
| `windows` | 15 | Needs a Windows host. |
| `google` | 1 | Google-internal logging service. |
| `jdk-cgroup` | 5 | Tests of HotSpot's `CgroupController::read_numerical_key_value`, which no code Bazel reaches calls. They have no stub (removed 2026-12-23): `read_numerical_key_value_failure_cases`, `read_numerical_key_value_success_cases`, `read_numerical_key_value_null`, `read_numerical_key_beyond_max_path`, `read_numerical_key_file_not_exist` (test_cgroupSubsystem_linux.cpp). |
| `jvm` | 65 | The Java object model has no counterpart: `null` arguments, object identity and interning, `hashCode`, reflection and class inheritance of options classes, exception class checks at run time, JVM heap and `OutOfMemoryError`, stack trace elements and cause chains, JVM system properties, virtual threads, the class path, `ServiceLoader`. Eleven of the 76 proposed were refused and stay unported code (listed in the decisions entry of the same day). |
| `dead at the pin` | 20 | The product code under test has no caller in `src/main/java`: `TreeArtifactValue.MultiBuilder` (7), `RuleClass.Builder.setOutputFileKind` (4; `RuleClass.java:1517`), generated traversal roots (9; the only `isRootGenerated` is `ArtifactFunction.java:598`, which returns false). |
| `package-loader` | 18 | `lib/skyframe/packages` (`AbstractPackageLoader`, `BazelPackageLoader`): a library for other tools; nothing in the Bazel binary depends on it (its only users are its own tester and the `srcs` filegroups). The package is not ported. |

The counts in the table are the audit's rows, one per Rust test, not Java test methods. As Java
test methods: `java-ignored` 19, `windows` 11, `jdk-cgroup` 0 (tests of HotSpot's C++ code),
`serialization` the 49 methods of the audit's 51 rows plus the five `reduceForSerialization`
tests. In `dead at the pin`, 7 stubs carry the `setOutputFileKind` (fileset) reason today, not the
4 the cell names, so 23 stubs carry that category's reason against the cell's 20 (the count at the
ruling). (Note added 2026-12-23.)

Where the working tree already runs a test that was proposed here, the port stands.

Added to the `dead at the pin` category on 2026-12-22 (root; the 20 in the table is the count at
the ruling and is kept as such): 19 tests of four `lib/util/io` classes that nothing outside
their own files refers to in `src/main` or `src/tools` (bare-name grep by the sweep thread,
repeated by root), so `--test_output` and worker logs never pass through them:
`LinePrefixingOutputStreamTest` (5), `StreamDemultiplexerTest` (5), `StreamMultiplexerTest` (7),
`StreamMultiplexerParallelStressTest` (2). None has a port or a stub in `crates/`; the classes
carry `PORT: skipped (dead-at-pin)` lines in `crates/blaze_util/src/java_idioms.rs`.

Added on 2026-12-22, 19:05 (root; classified by the sweep thread and the query thread, each
"no caller" claim repeated by root with a bare-name grep over `src`, `tools` and `third_party`
of the pinned source): to `dead at the pin`, 39 tests: `RequestBatcherTest` (15; the class's one
other user is `SkyValueRetrieverTest`, a test of the out-of-scope serialization), `TaskGroupTest`
(14), `StripedKeyedLockerTest` (8), `SearchPathTest` (2; corrected at 21:54 from 1: the map's one match was another class's `test_basic`), and from the query thread's
read `ConcurrencyMeterTest` (11), `LineBufferedOutputStreamTest` (2), `RelativePackageNameResolverTest`
(10), which makes 62 with those. To `jvm`: `ThreadSafetyTest` (1; annotations with no behaviour),
`LatestObjectMetricExporterTest` (1; it tests that weak references are collected),
`PostGCMemoryUseRecorderTest` (15), `FileHandlerQuerierTest` (6), the Java-idiom classes replaced by
Rust's own types: `ValueOrExceptionTest` (8), `EitherTest` (5), `PairTest` (2),
`SnapshottableBiMapTest` (13), three of `CollectionUtilsTest` (null checks). Under the starlark-rust
decision: `ParserInputTest` (5), `EvalUtilsTest` (8). `windows`: `SleepPreventionModuleTest` (1),
`WindowsPathOperationsTest.testGetLongPath` (1; `testShortNameMatcher` is ported, the function is).
Tests of concurrency classes that are live in Java but replaced by the evaluator's own
structures (`QuiescingFuture` 9, `ConcurrentFifo` 6, `PaddedAddresses` 1,
`WorkStealingThreadPoolExecutor` 6, `IncrementableCountDownLatch` 7, `MoreFutures` 5,
`SettableFutureKeyedValue` 5, `PooledInterner` 5, `MemoizingInterruptibleSupplier` 8,
`MultisetSemaphore` 6) are NOT ruled here: they are the engine owner's to classify, and
`MultisetSemaphore` becomes a port if SkyQuery's port uses it.

Added on 2026-12-22, 19:08 (root; the config owner's read): `BzlLoadThreadOwnerTest` (3) joins
`serialization` (each test serializes the owner and reads it back; the production side is skipped
under that ruling in `blaze_sky_loading` `bzl_load.rs:447-449`); `CachedBzlLoadDataTest` (1) falls
under the bzl-inlining row above (the class it builds by hand has no port);
`GlobDescriptorTest.testSerialization` (1) joins `serialization`. `StarlarkFileTest` (4) and
`PrinterTest` (3) are NOT ruled out: they are interpreter tests and go with the other
`net/starlark` classes to the owner of `blaze_starlark`; only the parts that format raw Java
objects (`null`, a Java `Integer` or `double` passed to `Starlark.format`) are `jvm`.

Added on 2026-12-22, 19:13 (root; the engine owner's read of the ten replaced concurrency classes,
58 tests, table `~/.cache/blaze/work/i3/concurrency-test-classes-2026-12-22.md`; bare-name greps
over `src/main`, `src/tools` and `third_party`): `serialization` 14 (`QuiescingFutureTest` 9,
`SettableFutureKeyedValueTest` 5: every user is under `skyframe/serialization`); `dead at the pin`
19 (`ConcurrentFifoTest` 6 and `PaddedAddressesTest` 1, whose only user is the dead
`RequestBatcher`; `IncrementableCountDownLatchTest` 7, only user the dead `TaskGroup`;
`MoreFuturesTest` 5, the two tested methods have no caller outside their file); the
`--experimental_async_execution` row 6 (`WorkStealingThreadPoolExecutorTest`); `jvm` 12
(`MemoizingInterruptibleSupplierTest` 8; `PooledInternerTest` 4, heap layout only);
`MultisetSemaphoreTest` 6 under SkyQuery's declared deviation SQ-3 (its port is sequential and
passes no semaphore), which replaces the sentence above about it. One test stays owed:
`PooledInternerTest.noGlobalPoolTestIntern` (equal values give one instance), to be written
against `blaze_cmdline`'s interner.
`LineFlushingOutputStream` has no test class at the pin.

Added on 2026-12-24, 00:43 (root; the query owner's read, `MultisetSemaphore` row of 2026-12-24 in
the table above): the reason for `MultisetSemaphoreTest` (6) is no longer SkyQuery's deviation
SQ-3. At the pin every production semaphore is the unbounded one, whose `acquireAll` and
`releaseAll` do nothing, and the bounded builder (`MultisetSemaphore.java:106`) is called only by
that test class (bare-name grep over `src/`: six callers, all in `MultisetSemaphoreTest.java`). The
six tests test a class with no production user: `dead at the pin`. Root's ruling of 2026-12-23
that the package semaphore was a missing part of SkyQuery is withdrawn.

Added to `dead at the pin` on 2026-12-22 (root): the 12 tests of `EvictableSupplierTest`
(`lib/supplier/EvictableSupplier.java`). The class is named only in its own file and its test in
all of `src/` (bare-name grep by the sweep thread, repeated by root over main, test and tools); it
carries skip lines in `crates/blaze_util/src/concurrent.rs`.

Added on 2026-12-22, 21:59 (root; the sweep thread's read of its six crates, method by method; the
counts checked by root in the pinned test files): `GcThrashingDetectorTest` (9) joins `jvm`: all
nine feed `MemoryPressureEvent`s to `GcThrashingDetector.handle`, the detector of the row
"`GcThrashingDetector` and `GcChurningDetector`" in the table above, which has no port because
Blaze has no garbage collector to report on. `CompletionContextTest.fileset_noExpansion` and
`fileset_withExpansion` (2) join `dead at the pin` (filesets, ruling of 2026-12-04: only Google's
unreleased fileset rule creates them, and `completion_context.rs` checks that no artifact is one);
the class's other two tests are ported in `crates/blaze_bep/tests/completion_context_test.rs`.
The same read found that these six crates (`blaze_vfs`, `blaze_util`, `blaze_events`,
`blaze_optdefs`, `blaze_options`, `blaze_bep`) owe no test of the sweep thread's: the Java map of
57p counted 331 unmatched methods there, and all but six are macro-generated tests, markers on
nested test classes, methods ruled out in this file, or classes ported since. The six are owed by
other threads: `JavaOptionsTest` (1, the config thread) and `analysis/TargetCompleteEventTest` (5, the
analysis thread).

Added on 2026-12-22, 22:04 (root; the sweep thread's read of `blaze_exec`'s test classes):
`DarwinSandboxedSpawnRunnerTest` (2: `testSimpleExecution`, `testSupportsParamFiles`) needs a
macOS host and tests the macOS sandbox runner, which has no port because Blaze targets Linux
x86-64 only. It is counted with `windows` as a test that needs another host system (16 with it).

Added on 2026-12-22, 22:08 (root; the sweep thread's read of `blaze_analysis`'s test classes, each
"no caller" claim repeated by root with a bare-name grep over `src`, `tools` and `third_party` of
the pinned source): to `dead at the pin`, 13 tests: `ComparingTransitionTest` (10; the class is a
debugging aid named only in its own file, its test and a comment of
`FunctionTransitionUtil.java:673-679`), `TestProgressTest` (2; `TestProgress` is named only in its
own file and its test), `UtilTest.testContainsHyphen` (1; `Util.containsHyphen` has no caller but
this test). The three classes carry skip lines in `crates/blaze_config/src/transition_factories.rs`
and `crates/blaze_analysis/src/lib.rs`.

Added on 2026-12-22, 22:12 (root; the reads of the sweep thread and of the thread porting
`blaze_analysis`'s tests). To `jvm`, 3 tests: `AnalysisUtilsTest.checkProviderSucceedsOnClassAnnotatedWithAutoValue`
and `checkProviderFailsOnClassGeneratedByAutoValue` (`AnalysisUtils.checkProvider`,
`AnalysisUtils.java:159`, rejects at run time a class that `@AutoValue` generated; a Rust provider
type is fixed at compile time and no generated class exists), and
`StarlarkThreadTest.testBindToNullThrowsException` (a `null` argument). Under the starlark-rust
decision, 13 tests of the Java interpreter's own API, which starlark-rust replaces:
`StarlarkThreadTest.testLookupAndUpdate` and `testDoubleUpdateSucceeds` (Java's `Module` API), and
11 of `StarlarkListTest` (`listAfterRemoveHasExpectedEqualsAndHashCode`, `testListAddWithIndex`,
`testCannotMutateAfterShallowFreeze`, `testWrapTakesOwnershipOfArray`,
`testOfReturnsListWhoseArrayElementTypeIsObject`, `immutableSingleton`, `immutableMultiElement`,
`lazyImmutable`, `testStarlarkListToArray`, `testTupleToArray`, `concat_failsCleanlyOnOverflow`).
NOT ruled out, and owed: the other four of `StarlarkThreadTest` and
`testVariableIsReferencedBeforeAssignment` (language behaviour seen from outside);
`StarlarkListTest.testCopyOfTakesCopy` and `testMutatorsCheckMutability` (`copyOf` is ported in
`crates/blaze_starlark/src/list.rs`); the eight `AnalysisUtilsTest.stampingEnabled_*` methods:
`AnalysisUtils.isStampingEnabled` has no caller in `src/main/java`, but `CcCommonTest.java:1037`, a
test that is owed, calls it, so the method is ported and its tests with it.

Added on 2026-12-22, 22:46 (root; the reads of the sweep thread and of the patch owner). Dead at the
pin, 18 tests: `LexerTest.testStringLiteralUnquote` (`LexerTest.java:724`; `StringLiteral.unquote`
has no caller but that test, `LexerTest.java:745` and `:750`), and the 17 methods of
`NodePrinterTest` that print statements, `def` signatures and whole files (`assignmentStatement`
`:241`, `augmentedAssignmentStatement` `:247`, `assignmentStatementWithTypeAnnotation` `:253`,
`expressionStatement` `:260`, `defStatement` `:266`, `defStatementWithTypeAnnotations` `:317`,
`typeAnnotations` `:368`, `typeAliasStatement` `:385`, `ellipsisExpression` `:395`, `flowStatement`
`:420`, `forStatement` `:437`, `ifStatement` `:472`, `loadStatement` `:519`, `varStatement` `:527`,
`returnStatement` `:534`, `file` `:548`, `comment` `:560`): at the pin only expressions are printed
outside tests. The limit of that claim: an implicit string conversion of a statement node (a `+`
with a string, a format argument) does not name the method, and was searched by grep for the usual
shapes only. The 17 expression methods of `NodePrinterTest` are owed (the patch owner). Under the
starlark-rust decision, 12 tests: `ResolverTest.testBindingScopeAndIndex_basic`,
`_bindingAfterFirstUse`, `_functionBlock`, `_nestedFunctions`, `_comprehensions`, `_loads`,
`_functionAnnotations`, `_varAnnotations`, `_typeAlias`, `_cast`,
`_typeSyntaxNotResolvedWhenFlagDisabled` and `_genericTypeVars_notResolved`
(`ResolverTest.java:465-636`). They assert the scope and the slot index the Java resolver stores
on each identifier; starlark-rust keeps its own. The one Java reader outside the interpreter that
is ported, `TypeResolver.java:226`, reads only identifiers that introduce a name, and the Rust
`set_type` (`crates/blaze_starlark/src/syntax/java/type_resolver.rs:65`, `:67`) reads those from the table
`bind` fills (`syntax/java/resolver.rs:428`), by the patch owner's read; nothing is guessed there. The other 53
`ResolverTest` methods are ported and run.

Added on 2026-12-22, 22:51 (root; the sweep thread's read of `blaze_cc_features`'s test classes). To
`java-ignored`, 3 tests of `CcCommonTest` that Java does not run at the pin, each
`@Ignore("(b/484481656): Starlark does not support warnings.")`:
`testCcLibraryBadIncludesWarnedAndIgnored` (`CcCommonTest.java:779`),
`testCcLibraryUplevelIncludesWarned` (`:795`) and `testIncludeAbsoluteHeaders` (`:1053`). They
were not among the 22 counted in the table above, so 25 are in that category today. The other 69
methods of `CcCommonTest` (every one the pin runs) are ported and run in
`crates/blaze_sky_top/src/tests/cc_common_test.rs` (query-6, 2026-12-23), `testClangClParameters`
among them; the Rust test at `crates/blaze_rules/src/cpp/cpp_compile_action.rs:3873` is a unit test
of the copts parsing only and does not stand for the Java method.

Added on 2026-12-22, 22:54 (root; the sweep thread's read of `StarlarkInfoTest`). Not ported, 1
test: `StarlarkInfoTest.testSortPairs` (`StarlarkInfoTest.java:167`). It checks the hand-written
in-place quicksort `StarlarkInfoNoSchema.sortPairs` (`StarlarkInfoNoSchema.java:154`; one caller,
`toTable`, `:103`) against `Collections.sort` on random arrays. Blaze has no such function: the
pairs are sorted by the library sort with Java's string order
(`crates/blaze_starlark/src/structs.rs`, `new_interned`, with its `PORT: skipped (rust-idiom)`
line), so a port would compare a library sort with itself. One difference the read found, listed
and not a reason for the ruling: the Java test's input has one repeated key at length 987 and
`sortPairs` keeps both copies, while `new_interned` drops the earlier of two equal names, standing
in for the map that Java's callers pass (`StarlarkInfo.create` takes a `Map`). The other six
methods of the class are owed, in `crates/blaze_packages/tests/starlark_info_test.rs`.

Added on 2026-12-22, 23:05 (root; the sweep thread's read). Under the starlark-rust decision, 1 more
test, changing the paragraph of 22:12 above, which called it owed: `StarlarkListTest.testCopyOfTakesCopy`.
It checks that `StarlarkList.copyOf` with a live `Mutability` gives a list that does not share
storage with the Java list it was made from. `crates/blaze_starlark/src/list.rs` ports only the
immutable form (`list_immutable_copy_of`); a mutable list is starlark-rust's own allocation, made
from an owned vector, and starlark-rust exposes no list mutation outside the evaluator. So 12 of
`StarlarkListTest` are under the decision; `testMutatorsCheckMutability` is ported and runs
(`crates/blaze_starlark/tests/starlark_list_test.rs`).

Added on 2026-12-22, 23:09 (root; query-6's read of `blaze_skyframe`'s test classes). To
`serialization`, 1 test: `SkyKeyTest.testHashCodeTransience` (`SkyKeyTest.java:30`). It counts the
calls of a key argument's `hashCode` before and after the key is serialized and read back
(`RoundTripping.roundTrip`): the cached hash of `AbstractSkyKey` is not serialized and is computed
again. Blaze has no Skyframe serialization, so there is nothing to read back. With it, 75 tests are
in that category today. By the same read, of the 49 tests the Java map called unmatched in that
crate, 36 are ported, 5 are the rows above, and 7 are owed (`GraphTraversingHelperTest`, all of it).

Added on 2026-12-22, 23:10 (root; the execution owner's read of `FileSystemUtilsTest`, checked by
root's own grep over `src`, `tools` and `third_party`). Dead at the pin, 2 tests:
`FileSystemUtilsTest.testCommonAncestor` (`FileSystemUtilsTest.java:166`) and `testRelativePath`
(`:173`). `FileSystemUtils.relativePath` (`FileSystemUtils.java:98`) has no caller but that test,
and `commonAncestor` (`:76`, `:87`) none but that test and `relativePath` itself. Not dead, and
owed with their tests: `getWorkingDirectory` (`CommandEnvironment.java:459`), `readWithKnownFileSize`
(five callers in the bzlmod and Skyframe functions), `writeIsoLatin1` (`BlazeWorkspace.java:422`),
`getFileSystem` (`BlazeWorkspace.java:190`), and `appendIsoLatin1`, which no production code calls
but four other owed test classes do.

Added on 2026-12-22, 23:14 (root; the execution owner's read, checked by root's grep). This corrects
the paragraph above: `FileSystemUtils.getFileSystem` (`FileSystemUtils.java:891`) is dead at the
pin, and with it 1 more test, `FileSystemUtilsTest.testGetFileSystem` (`FileSystemUtilsTest.java:828`).
Its one caller is `BlazeWorkspace.java:190`; that value is read only by
`CommandEnvironment.determineOutputFileSystem` (`CommandEnvironment.java:989`), whose one caller
(`BuildStartingEvent.java:69`) stores it in `BuildStartingEvent.outputFileSystem`, and
`outputFileSystem()` appears only at its declaration (`BuildStartingEvent.java:45`). The method it
forwards to, `FileSystem.getFileSystemType`, is skipped on the same chain in four files already
(`path_transforming_delegate_file_system.rs`, `in_memory_fs.rs`, `remote_action_file_system.rs`,
`remote_external_overlay_file_system.rs`). So three tests of `FileSystemUtilsTest` are dead at the
pin, and four methods stay owed: `getWorkingDirectory`, `readWithKnownFileSize`, `writeIsoLatin1`,
`appendIsoLatin1`.

Added on 2026-12-22, 23:25 (root; the sweep thread's read of `blaze_build_config`'s test classes, the
lines checked by root). `java-ignored`, 2 more tests Java does not run at the pin, each
`@Ignore("https://github.com/bazelbuild/bazel/issues/22453")`:
`BuildConfigurationKeyMapProducerTest.createKey_platformFlags_accumulate`
(`BuildConfigurationKeyMapProducerTest.java:244`) and
`BuildConfigurationKeyProducerTest.createKey_platformFlags_accumulate`
(`BuildConfigurationKeyProducerTest.java:394`). That makes 27 in the category. The Rust port of the
first keeps its test with `#[ignore]` carrying Java's reason, as the config owner staged it; the
second gets the same when its class is ported.

Added on 2026-12-22, 23:29 (root; the sweep thread's read of `blaze_sky_analysis` and `blaze_rules`,
the lines checked by root). `java-ignored`, 1 more:
`BuildOptionsScopeFunctionTest.buildOptionsScopesFunction_returnsCorrectScope`
(`BuildOptionsScopeFunctionTest.java:110`, `@Ignore("TODO(b/359622692): ...")` at `:109`); 28 in
the category. `serialization`, 1 more:
`LtoBackendActionTest.serializationRoundTrip_resetsInputs` (`LtoBackendActionTest.java:262`), which
runs the action through `SerializationTester` and checks the deserialized structure; 76 in that
category. The other four unported methods of `LtoBackendActionTest` are owed.

Added on 2026-12-22, 23:32 (root; the sweep thread's read of `blaze_packages`, the Java read by root).
`serialization`, 1 more: `CallStackTest.serialization` (`CallStackTest.java:137`), which writes two
call stacks through `ObjectCodecs`' memoizing serialization context and reads them back; 77 in that
category. Its old ignored stub in `crates/blaze_packages/src/package/call_stack.rs` becomes a
comment (the packages owner).

Added on 2026-12-23, 00:57 (root; the patch owner's JVM run, the Java read by root). `java-ignored`,
1 more: `SymbolGeneratorTest.localSymbol_equalityAndHashCode` (`SymbolGeneratorTest.java:28`); 29 in
that category. Java does not run it at the pin: the `java_test` target `EvalTests`
(`src/test/java/net/starlark/java/eval/BUILD`) compiles the file but has no `test_class`, so it runs
the suite `EvalTests`, and `EvalTests.java:20-38` does not list `SymbolGeneratorTest`. Run, the method
would fail: it puts `s1a` and `s1aPrime` (two generators of one owner, index 0 each) into different
equality groups and asserts them unequal (`:55`), while `LocalSymbol.equals`
(`SymbolGenerator.java:137-144`) compares owner and index and so makes them equal. The patch owner ran
the comparison on the oracle's JDK with the oracle's server jar: `s1a.equals(s1aPrime)` is `true`
(`~/.cache/blaze/work/debugger-fix/sd1/symcheck.txt`). The port follows `equals`, not the test: the
ignored body becomes a comment naming this row, and a `blaze_only_*` test keeps the assertions of
`:28` that Java's code satisfies and asserts `s1a == s1aPrime`. The class's other two methods
(`:59`, `:92`) are ported and pass; Java does not run them either, and nothing in them disagrees
with the code.

Added on 2026-12-23, 01:31 (root; the patch owner's port, the Java read by root). One assertion of
two ported methods, no test added to any count: `ParserTest.testParseFileStackOverflow`
(`ParserTest.java:2206`) and `testParseExpressionStackOverflow` (`:2215`) each assert that the error
message contains `parseDictEntry` (`:2209`, `:2219`), the name of a Java stack frame. Java appends
the stack trace of the `StackOverflowError` to the message (`Parser.java:282-286`, `:1385-1389`,
`Throwables.getStackTraceAsString`); Blaze has no Java stack and its message ends before that part.
Category `jvm`. The methods' other assertions are ported and hold word for word (`internal error:
stack overflow`, `Please report the bug`, `include the text of foo.star`, `while parsing Starlark
expression <<{{{{`); both Rust tests carry a comment naming this paragraph. The depth at which the
error appears is not Java's, which has no fixed depth: see the note on `PARSER_STACK_BUDGET_BYTES`
in `crates/blaze_starlark/src/syntax/java/parser.rs`.

Changed on 2026-12-23, 01:57 (root; found by the sweep thread's bare-name grep, repeated by root
over `src`, `tools` and `third_party` of the pinned source): `GenericTypeHelperTest` (7 methods,
`GenericTypeHelperTest.java`) moves from its row of 2026-12-04 (reason given there: the Rust
compiler checks what the helper inspects) to `dead at the pin`. The name `GenericTypeHelper`
occurs in two files only, `common/options/GenericTypeHelper.java` and the test itself; there is
no caller, no static import and no use from `OptionsData`, so the earlier reason named a use that
does not exist at the pin. The count of 7 is unchanged and moves with the class. The comments in
`crates/blaze_options/src/lib.rs` and `crates/blaze_options/tests/generic_type_helper_test.rs`
are reworded to `PORT: skipped (dead-at-pin)` in the sweep thread's step of the same day.

Corrected on 2026-12-23, 01:59 (root; found by the remote thread's accounting of the twelve
`lib/concurrent` test classes, table `~/.cache/blaze/work/remote-9/w23/concurrent-accounting.md`):
(1) the sentence above that `PooledInternerTest.noGlobalPoolTestIntern` "stays owed" is out of
date. The method (`PooledInternerTest.java:43`, `pooledInternerInterner_noGlobalPoolTestIntern`)
is ported and runs as `pooled_interner_interner_no_global_pool_test_intern` in
`crates/blaze_cmdline/src/interner.rs`; nothing of the class is owed. (2) The older paragraph that
lists ten concurrency structures as "NOT ruled here" is superseded by the classification that
follows it (2026-12-22, 19:13): every one of those classes has its row. The accounting found no
class to port and no new row: of the 86 tests of the twelve classes, 56 are `dead at the pin`,
14 serialization, 6 under the async-execution row, 6 under SQ-3 and 4 `jvm`.

Added on 2026-12-23, 02:03 (root; named by the test-port thread, the Java read by root).
`java-ignored`, 1 more: `StarlarkIntegrationTest.testNoRuleOutputsParam`
(`StarlarkIntegrationTest.java:3679`), under `@Ignore("http://b/344577554")` at `:3678`; 30 in that
category. No stub: the Rust file `crates/blaze_sky_top/src/tests/starlark_integration_test.rs`
names this paragraph in a comment when the class's batches reach that line.

Corrected on 2026-12-23, 02:07 (root; from query-6's comparison of this file with the method-level
map, `~/.cache/blaze/work/query-6/map/not-ported-proposal.md`; each point checked by root in the
Java or by grep). (1) The running totals of `serialization` in three paragraphs of 2026-12-22 and
2026-12-23 read 57, 58 and 59; they left out the 18 tests added by two earlier paragraphs
(`BzlLoadThreadOwnerTest` 3, `GlobDescriptorTest.testSerialization` 1, `QuiescingFutureTest` 9,
`SettableFutureKeyedValueTest` 5) and now read 75, 76 and 77. (2) A note under the category table
says that its counts are audit rows (Rust tests) and gives the Java method counts, and that 7 stubs
carry the fileset reason. (3) The `jvm` paragraph said 52 stubs; a grep of the tree finds 40. The
57 itself is not re-counted here. (4) The paragraph on `EvictableSupplierTest` now names its
category, `dead at the pin`. (5) `TargetCompleteEventTest` (5) is `lib/analysis`'s class; the class
of the same name under `lib/buildtool` has 7 methods. (6) Two method names in the rows table were
not Java's and are corrected: `bufferReadsAfterIntervalInGermany_usesPeriodAsSeparator`
(`ProgressInputStreamTest.java:128`) and `testHandle_minorUnlimitedFullLimit`
(`HighWaterMarkLimiterTest.java:123`). (7) Three `java-ignored` methods of `ModuleFileFunctionTest`
(`testLocalPathOverride` `:806`, `testCommandLineModuleOverrides` `:845`,
`testBuiltinModules_forBuiltinModules` `:1625`) run in Rust today
(`crates/blaze_bzlmod/tests/module_file_function_test.rs`); the port stands, and their old stubs in
`module_file_globals_test.rs` are removed by the bzlmod owner.

Added on 2026-12-23, 02:09 (root; the patch owner's port of `PrinterTest`, the Java read by root).
One assertion, not a test: `PrinterTest.testFormatPositional` (`PrinterTest.java:103`) asserts at
`:110-111` that `format("%s %s %s", StarlarkInt.of(1), null, StarlarkInt.of(3))` is `1 null 3`. A
Java `null` among the arguments has no Starlark value, so there is nothing to pass in its place.
Category `jvm`. The method's other assertions are ported in
`crates/blaze_starlark/tests/printer_test.rs` (Java's `Integer` and `Double` arguments are Starlark
ints and a float there, with the same expected texts); the test carries a comment at the
assertion's place. No count changes: the method is ported.

Added on 2026-12-23, 02:09 (root; named by the sweep thread, the Java read by root).
`serialization`, 1 more: `FileAccessExceptionTest.testCodec` (`FileAccessExceptionTest.java:28`),
the class's only method: a `SerializationTester` round trip of a `FileAccessException` that
compares the message; 78 in that category. No stub.

Added on 2026-12-23, 02:12 (root; raised by the execution thread, the Java read by root). One
parameter value, not a test: `VirtualActionInputTest` (`VirtualActionInputTest.java:42-57`) runs
`testAtomicallyWriteRelativeTo` (`:60`) and the method at `:80` once per `FileSystemType`, and the
value `JAVA` builds a `JavaIoFileSystem`. That class is not ported: Bazel uses it only when its
JNI library cannot be loaded (`BazelFileSystemModule.java:89-93`, `JniLoader.isJniAvailable()`
false), `WindowsFileSystem` extends it, and `FileContentsProxy` names it in a comment; Blaze has no
JNI and always has its native file system. Category `jvm`. Both methods are ported and run for
`IN_MEMORY` and `NATIVE` in `crates/blaze_exec/tests/virtual_action_input_test.rs`; the `JAVA`
case is a comment there, with no `#[ignore]` stub. No count changes.

Added on 2026-12-23, 02:41 (root; named by the analysis thread with its port of
`BazelRuleClassProviderTest`, the Java read by root). `windows`, 1 more:
`BazelRuleClassProviderTest.pathOrDefaultOnWindows` (`BazelRuleClassProviderTest.java:169`). It
calls `pathOrDefault(OS.WINDOWS, ...)` and expects the default path built from `SYSTEMROOT`
(`System32`, `WindowsPowerShell\v1.0`). The method takes the system as an argument, so Java runs
it on any host; Blaze is for Linux x86-64 only and its `path_or_default` has no Windows part, so
there is no code for the test to judge. The class's other 15 methods are ported in
`crates/blaze_sky_top/src/tests/bazel_rule_class_provider_test.rs`, which carries a comment at this
method's place and no stub. The running total of `windows` is not restated here: the earlier
paragraphs give 15 at the ruling, `SleepPreventionModuleTest` (1),
`WindowsPathOperationsTest.testGetLongPath` (1) and one more counted with it; this is one more.

Added on 2026-12-23, 03:06 (root; found in the method-level map's list for `blaze_collect`, the
Java read by root). `serialization`, 4 more: `DeferredNestedSetCodecTest` (`empty` `:33`,
`singleton` `:45`, `array` `:58`, `diamond` `:73` of
`collect/nestedset/DeferredNestedSetCodecTest.java`). The first three are `SerializationTester`
round trips of nested sets through `DeferredNestedSetCodec`; `diamond` builds `ObjectCodecs` with
that codec (`:87`) and round-trips a diamond-shaped set. The codec is not ported
(`crates/blaze_collect/src/nestedset/mod.rs:6`, the `PORT: skipped, serialization` line). 82 in
that category. No stub.

Added on 2026-12-23, 03:43 (root; raised by the execution thread with its port of
`FileWriteStrategyTest`, the Java read by root). One assertion, not a test:
`FileWriteStrategyTest.writeOutputToFile_errorInWriter_returnsFailure`
(`exec/FileWriteStrategyTest.java:118`) asserts at `:135` that the cause of the
`EnvironmentalExecException` is the same object as the injected `IOException`
(`hasCauseThat().isSameInstanceAs`). The port's exec exception carries the cause as its
`Throwable.toString` text and keeps no cause object, so identity cannot be kept. Category `jvm`,
assertion-level. The method is ported for all three failure modes in
`crates/blaze_exec/tests/file_write_strategy_test.rs` and asserts the message
`java.io.IOException: oh no!` in its place, with both exit-code assertions of the Java. No stub,
no count changes.

Added on 2026-12-23, 04:09 (root; named by the remote thread's read of the map's unmatched list
for the server thread's crates, each Java file and each grep read again by root). No stub for any.
`jvm`, 6 more: `SimpleLogHandlerTest` (5 of `util/SimpleLogHandlerTest.java`:
`getLoggerFilePath_onSimpleLogHandler_withFile_returnsPath` `:453`,
`getLoggerFilePath_onSimpleLogHandler_withoutFile_returnsEmpty` `:471`,
`getLoggerFilePath_onUnsupportedLogHandler_fails` `:482`,
`getLoggerFilePath_onMissingLogHandler_fails` `:494`, `publish_handlesInterrupt` `:502`). The
first four test the `LogHandlerQuerier` lookup of a handler's file through a
`java.util.logging.Logger` (the class of the `FileHandlerQuerierTest` row); Blaze asks its one
handler directly. The fifth tests that the thread's interrupt flag survives the handler's I/O.
Ruled on 2026-12-04 and until now recorded only in a comment
(`crates/blaze_runtime/src/server_log.rs`). And, `jvm` too, `ThreadUtilsTest.smoke`
(`util/ThreadUtilsTest.java:37`): it asserts the bug report of
`ThreadUtils.warnAboutSlowInterrupt` and the method names in the Java stack trace it wraps (the
longest stack of all Java threads); the port writes the first log line and skips the thread dump
and the report (`crates/blaze_server/src/command_manager.rs`, the `PORT: skipped, JVM-only`
lines).
`dead at the pin`, 7 more: `PathFragmentFilterTest` (4 of `util/PathFragmentFilterTest.java`:
`emptyFilter` `:43`, `inclusions` `:50`, `exclusions` `:63`, `inclusionsAndExclusions` `:76`); a
bare-name grep of `PathFragmentFilter` over `src/main` finds only its own file and
`util/BUILD`, and the class is not ported (`crates/blaze_util/src/java_idioms.rs`, the
`PORT: skipped (dead-at-pin)` lines). And the three `joinLines` tests of
`util/StringUtilitiesTest.java` (`emptyLinesYieldsEmptyString` `:30`, `twoLinesGetjoinedNicely`
`:35`, `aTrailingNewlineIsAvailableWhenYouNeedIt` `:40`): `StringUtilities.joinLines`
(`StringUtilities.java:48`, `:55`) is called only from test code (the blackbox framework under
`src/test`), and it is not ported. The other four methods of `StringUtilitiesTest` are ported.

Added on 2026-12-23, 04:19 (root; named by the test-port thread at the start of its port of
`RuleConfiguredTargetTest`, the Java read by root). `serialization`, 1 more:
`RuleConfiguredTargetTest.testCodec` (`analysis/RuleConfiguredTargetTest.java:772`). It round-trips
a `RuleConfiguredTarget` through `roundTripWithSkyframe` with `ObjectCodecs` built from the
analysis codec registry and compares the result. 83 in that category. No stub; a comment in the
ported test file names it in the method's place.

Added on 2026-12-23, 06:00 (root; asked by the test-port thread with its first batch of
that class, the Java read by root). `jvm`, 1 more:
`PackageLoadingTest.testASTIsNotRetained` (`pkgcache/PackageLoadingTest.java:228`). Its one
assertion is `MoreAsserts.assertInstanceOfNotReachable(pkg1, StarlarkFile.class)`
(`testutil/MoreAsserts.java:56`), which walks the JVM object graph from the package by reflection
and fails if it reaches a `StarlarkFile`; it is the helper's only caller. There is no object
graph to walk in Rust: what a `Package` holds is fixed by its type, and the syntax tree is
consumed by compilation before the package is built. No stub; a comment in the ported test file
names it in the method's place.

Added on 2026-12-23, 06:46 (root; reported by the sweep thread, the pin read by root).
`dead at the pin`, 1 more: `FastHotKeyAtomicLongMapTest.simple`
(`concurrent/FastHotKeyAtomicLongMapTest.java:29`). The class under test,
`concurrent/FastHotKeyAtomicLongMap.java`, is named by no other file under `src/` at the pin
than its own test (a grep of the bare class name over `src`, `third_party` and `tools`), so the
product never builds one. `crates/blaze_util/src/concurrent.rs:75-80` carries its six
`PORT: skipped` lines. No stub.

Added on 2026-12-23, 06:50 (root; proposed by the test-port thread, both methods read by root).
`serialization`, 1 more: `ConfiguredTargetKeyTest.testCodec`
(`skyframe/ConfiguredTargetKeyTest.java:29`), which hands five keys to a `SerializationTester`
and runs its round trips, with the value-sharing codec in one of its two parameter cases. And,
`serialization` too, `UnresolvedSymlinkActionTest.testCodec`
(`analysis/starlark/UnresolvedSymlinkActionTest.java:165`), which writes the action through a
`SerializationTester` and compares four fields of the copy read back. Neither asserts anything
outside the round trip. No stub; a comment in each ported test file names the method in its
place.

Added on 2026-12-23, 06:52 (root; the size given by the analysis thread, the pin read by root).
`dead at the pin`, 5 more, the "sandwich" tests of `BuiltinsInjectionTest`
(`skyframe/BuiltinsInjectionTest.java`): `BuiltinsInjectionTest.nativeRulesCanUseSymbolsFromBuiltins`
(:723), `BuiltinsInjectionTest.nativeRuleFailsToFindUnknownBuiltin` (:737),
`BuiltinsInjectionTest.nativeRulesCanCallFunctionsDefinedInBuiltins` (:754),
`BuiltinsInjectionTest.nativeRulesCanPassCtxToBuiltinsDefinedHelpers` (:777) and
`BuiltinsInjectionTest.nativeRulesCanDisplayUsefulStarlarkStackTrace` (:796); each of the five is
`dead at the pin`. They test `RuleContext.getStarlarkDefinedBuiltin`
(`analysis/RuleContext.java:1016`) and `RuleContext.callStarlarkOrThrowRuleError` (:1036) through
three native rule factories defined in the test. A grep of the two bare method names over
`src/main` and `src/tools` finds only the two definitions: no native rule at the pin looks a
symbol up in `exported_to_java` or calls a Starlark function on its own thread
(`AnalysisEnvironment.getStarlarkDefinedBuiltins`, :132, has the first method as its one caller).
The last three would also need a Starlark thread for a native rule's `RuleContext`
(`getStarlarkThread`, `initStarlarkRuleContext` on the native path), which no product path
builds a caller for. This replaces root's earlier word that the five were owed. No stub; a
comment in `crates/blaze_packages/tests/builtins_injection_test.rs` names them, and
`RuleContext`'s `PORT: skipped` line names both methods.

Added on 2026-12-23, 06:57 (root; bookkeeping asked by the query thread after its map run of
06:47, no new ruling: each clause repeats a ruling above in the form the method map reads, with
the class and method names written out).
`dead at the pin`: `StringUtilitiesTest.emptyLinesYieldsEmptyString` (:30); `dead at the pin`:
`StringUtilitiesTest.twoLinesGetjoinedNicely` (:35); `dead at the pin`:
`StringUtilitiesTest.aTrailingNewlineIsAvailableWhenYouNeedIt` (:40) (the `joinLines` paragraph
of 2026-12-23 above).
`package-loader`, 18: `AbstractPackageLoaderTest` (16) and `BazelPackageLoaderTest` (2) (the
category row of the table; their file `crates/blaze_sky_loading/tests/package_loader_test.rs`
holds one comment per method and no stub).
`serialization`: `EnvironmentGroupTest.reduceForSerialization_hasConsistentValues` (:117);
`serialization`: `InputFileTest.testReduceForSerialization` (:93); `serialization`:
`OutputFileTest.testReduceForSerialization` (:180); `serialization`:
`PackageGroupTest.testReduceForSerialization` (:522); `serialization`:
`RuleTest.testReduceForSerialization` (:292) (the five `reduceForSerialization` tests of the
category row; a comment in each ported test file names the method).
`dead at the pin`: `StarlarkIntegrationTest.StarlarkIntegrationTestsWithInlineCalls.testRecursiveLoad`
(`starlark/StarlarkIntegrationTest.java:3764`); `dead at the pin`:
`StarlarkIntegrationTest.StarlarkIntegrationTestsWithInlineCalls.testRecursiveLoad2` (:3787).
Both are overrides in the subclass that switches bzl inlining on
(`usesInliningBzlLoadFunction`, :3758), and bzl inlining has no caller in the product (the
bzl-inlining row of 2026-12-22 in the table above). The base class's two methods of the same
names are ported.

State of the `jvm` category on 2026-12-13 (the sweep thread's read of the tree at `a30e3047`
plus the working tree; table `~/.cache/blaze/work/sweep-2/reports/jvm-now-run.tsv`): of the 65
accepted, 5 have since been ported and run (`shares_common_tail`; the two
`schemaful_provider_with_depset_*` tests; `remove_package_node_not_present_in_graph` and
`remove_package_node_no_value_weak_intern_labels_no_crash`), so 60 are not applicable today.
The 65 in the table is the count at the ruling and is kept as such.
On 2026-12-22 three more were ported and run (the remote thread, landed 13:57:22: the three
`http.nonProxyHosts` tests of `proxy_helper_test`, with the proxy system properties read as Java
reads them), and five stubs were removed under the amendment above, so 57 are not applicable
today, 40 of them with a stub (counted 2026-12-23; the 52 written here before was wrong).
On 2026-12-23 three more were ported and run (the sweep thread, landed 10:38: `test_virtual_thread`,
`test_virtual_thread_task_started_after_stop` and `test_virtual_thread_task_ended_after_stop` of
`profiler_test`, with the profiler's lanes of virtual threads ported: Profiler.java:1005-1150), so
54 are not applicable today, 37 of them with a stub (the three had one each).

Stubs removed on 2026-12-22 (the engine owner's step 1, landed 13:10:54; the amendment above), counted in the `jvm` row:

| Test (Java) | Why there is no body | Where the Blaze side is |
| --- | --- | --- |
| `ParallelEvaluatorTest.validateExceptionTypeInDifferentPosition` (`ParallelEvaluatorTest.java:2488`) | It checks, at run time, the Java exception classes given to `getValueOrThrow` (a supertype of `RuntimeException` is refused with an `IllegalStateException`). `get_value_or_throw` takes one concrete Rust error type, so there is no class to check. | `crates/blaze_skyframe/src/environment.rs` |
| `ParallelEvaluatorTest.validateExceptionTypeWithDifferentException` (`ParallelEvaluatorTest.java:2527`) | The same check, for `Exception`, `NullPointerException` and `InterruptedException`. | `crates/blaze_skyframe/src/environment.rs` |
| `MemoizingEvaluatorTest.injectGraphTransformer_transformedGraphUsedForInMemoryGraph` (`MemoizingEvaluatorTest.java:186`) | Not JVM-only: a consequence of the design. Blaze's graph is the concrete `InMemoryGraphImpl`, and `injectGraphTransformerForTesting` is ported as a listener hook on it, so `getInMemoryGraph` cannot return a substituted (mock) graph. The two other `injectGraphTransformer_*` tests are ported and run (`memoizing_evaluator_test.rs`). | `crates/blaze_skyframe/src/graph_listener.rs` |
| `InMemoryGraphTest.createIfAbsentBatch_skyKeyWithSkyKeyInterner` (`InMemoryGraphTest.java:99`) | It checks the identity of interned keys (`SkyKeyInterner`, `usePooledInterning`), a JVM memory measure. Blaze does not intern keys. | `crates/blaze_skyframe/src/in_memory_graph.rs` |
| `InMemoryGraphTest.cleanupPool_weakInternerReintern` (`InMemoryGraphTest.java:122`) | The same interning, through the weak interner's pool. | `crates/blaze_skyframe/src/in_memory_graph.rs` |

## Ruled not ported on 2026-12-12: the JDK XML scanner's buffer arithmetic

Category `jdk-internal`; root's ruling, which the user may reverse (docs/decisions.md, 2026-12-12).

- **Not ported:** JDK `com.sun.org.apache.xerces.internal.impl.XMLEntityScanner`: the buffer
  refill arithmetic, `load(offset, ...)` (`:1681-1740`), `arrangeCapacity` (`:1540-1580`), and the
  load sites in `peekChar`, `scanChar`, `scanName`, `scanQName`, `scanContent`, `scanLiteral`,
  `scanData`, `skipChar` and `skipSpaces`; and the call order of
  `XMLDocumentFragmentScannerImpl` that decides which of them meets the end of the buffer.
  About 800 to 1,000 lines of Rust if ported.
- **What Blaze does:** its `test.xml` reader reads in the JDK's chunks without the shift
  (`eager_chunk_start` in `blaze_exec`'s `xml_stream_reader.rs`, with a `// PORT:` paragraph).
- **Effect:** only for a `test.xml` with an undecodable byte (US-ASCII or UTF-16) after the root
  end tag, inside the few bytes by which a token kept across the buffer end shifts the JDK's
  read boundary, and only in `TestResultData.test_case` with
  `--test_summary=detailed|detailed_uncached`. Bad byte inside the shift: Java keeps the
  per-test-case detail, Blaze drops it. Root end tag inside the shift and the bad byte past
  Blaze's boundary: the reverse.
- **Evidence:** `~/.cache/blaze/work/debugger-fix/xerces-harness/run.sh` (the oracle's JDK 25.0.2
  and the oracle jar's `TestXmlOutputParser`, every read logged): on `asciib_16400_16424` the JDK
  reads [41, 8233) and then 8,190 bytes (boundary 16,423; Blaze 16,425). Test
  `oracle_asciib_16400_16424` in `blaze_exec/tests/test_xml_output_parser_round3_test.rs`,
  ignored with the ruled reason.

## Ruled not ported on 2026-12-12: DTDs, XML 1.1 and Java charsets in `test.xml`

Category `jdk-internal`; root's ruling, which the user may reverse (docs/decisions.md, 2026-12-12).

- **Not ported:** the parts of the JDK's StAX reader (Xerces, JDK 25.0.2) that `TestXmlOutputParser`
  reaches through `XMLInputFactory.newInstance()` (TestXmlOutputParser.java:55) for
  - a document type declaration with an internal subset (`[...]`);
  - one with an external identifier (`SYSTEM` / `PUBLIC`). Under these factory settings the JDK
    resolves a relative system id against the server's working directory (the workspace,
    `blaze.cc:1234`), or fetches a URL, reads the DTD and applies its entities and attribute
    defaults. It goes on silently only when the DTD cannot be read; an undeclared entity then
    expands to "";
  - XML 1.1 documents;
  - UCS-4 (`ISO-10646-UCS-4`, autodetected or declared), EBCDIC (`CP037`, autodetected), `ISO-10646-UCS-2`,
    and every encoding Xerces reads through a Java `Charset` other than UTF-8, UTF-16, ISO-8859-1
    and US-ASCII.
- **What Blaze does:** the per-test-case detail is left out exactly as when Java's
  `parseTestResult` returns null (TestStrategy.java:353-364, StandaloneTestStrategy.java:885),
  and one WARNING per test says why: `test.xml of <label>: <a DTD internal subset | a DTD external
  subset | XML 1.1 | encoding <name>> is not supported by Blaze's reader; per-test-case details
  are left out`. The build goes on. The six sites in `blaze_exec`'s `xml_stream_reader.rs`
  (`not_supported`) carry `// PORT: not applicable (root, 2026-12-12, jdk-internal)`.
- **Effect:** only in `TestResultData.test_case` with `--test_summary=detailed|detailed_uncached|testcase`
  (other formats do not parse `test.xml`), and only for such a document. A plain
  `<!DOCTYPE name>` with neither subset nor external id is read as the JDK reads it (no
  warning).
- **Evidence:** `~/.cache/blaze/work/debugger-fix/xerces-harness/run.sh` (the oracle's JDK and
  the oracle jar's `TestXmlOutputParser`; `READLOG_VALUE=1` prints the parsed `TestCase`) on
  `~/.cache/blaze/work/debugger-fix/xml-doctype/d1..d12`: plain DOCTYPE, SYSTEM, PUBLIC, an empty
  internal subset and an `http://127.0.0.1:9/` system id all parse. With `x.dtd` in the working
  directory, `&e;` and an `ATTLIST` default from it are applied (d6, d7). Without it, the entity
  becomes "" and the default is absent. A missing space before the system literal, `PUBLIC`
  without a system literal and a bad pubid character are exceptions (d10-d12). Tests:
  `oracle_version_11`, `oracle_doctype_internal`, `oracle_enc_windows1252`, `oracle_ucs4`,
  `oracle_q_doctype_system`, `oracle_int_noentity` (`test_xml_output_parser_test.rs`) and
  `parse_test_result_not_supported_warns` (`exec_standalone_test_strategy_test.rs`).
- **Leftover inside the ruling:** a malformed external identifier (no space before the system
  literal, `PUBLIC` without a system literal, a bad pubid character) is an exception in Java
  and a warning in Blaze; the detail is left out on both sides, so only the message differs.

## Ruled not ported on 2026-12-12: the JVM's CPU load (`--experimental_cpu_load_scheduling`)

Category `jdk-internal`; root's ruling, which the user may reverse (docs/decisions.md, 2026-12-12).

- **Not ported:** `OperatingSystemMXBean.getCpuLoad()` (JDK 25.0.2), the one reading behind
  `MachineLoadProvider.getCurrentCpuUsage()` (MachineLoadProvider.java:38, which multiplies
  it by `Runtime.availableProcessors()`). That covers `jdk.management`'s `OperatingSystemImpl.getCpuLoad`:
  `containerMetrics != null ? systemLoadTicks.getContainerCpuLoad() : getCpuLoad0()`.
  `getContainerCpuLoad` then takes one of these branches:
  - a CPU quota: cgroup usage over quota times periods;
  - CPU shares: host ticks scaled to the container's CPUs;
  - otherwise the cpuset's per-CPU load, or the host load.

  Under it sit the `jdk.internal.platform` cgroup v1/v2 CPU metrics and the native
  `libmanagement_ext` tick arithmetic over `/proc/stat`. About 900 to 1,100 lines of Rust if
  ported.
- **What Blaze does:** Bazel's side is ported: `MachineLoadProvider` (a trait, the tests' mock),
  `ResourceManager.initializeCpuLoadFunctionality`, `windowUpdate`, `scheduleCpuLoadWindowUpdate`
  (a fixed-rate window update thread) and the CPU-load branch of `isCpuAvailable`. The singleton's
  `getCurrentCpuUsage` is the declared gap. With `--experimental_cpu_load_scheduling` set,
  `configure_resource_manager` posts one WARNING per command:
  `--experimental_cpu_load_scheduling has no effect in Blaze: it reads the JVM's CPU load; local
  actions are scheduled as without it`. It then initialises the manager with
  `cpuLoadScheduling = false`, so no load is ever read and no window thread starts. The leaf and
  the warning carry `// PORT: not applicable (root, 2026-12-12, jdk-internal)`
  (`blaze_exec/src/actions/machine_load_provider.rs`, `resource_manager.rs`).
- **Effect:** only with `--experimental_cpu_load_scheduling` (experimental, off by default). Bazel
  then admits a local action by the machine's measured CPU load plus the window's estimate, at
  most 3 actions per CPU. Blaze admits by the resources the actions declare, as without the flag.
  That changes how many local actions run at once, never an output.
- **Evidence:** the oracle JDK's own classes, read with ASM 9.9 from Bazel's `third_party/asm`
  (`~/.cache/blaze/work/debugger-fix/jdk-classdump/run.sh jdk.management/com/sun/management/internal`).
  Its `getCpuLoad()D` is exactly the branch above. On this machine, the probe
  `jdk-classdump/CpuProbe` under the oracle JDK, run in the agents' slice, gave:
  - `Container.metrics()` is `CgroupMetrics` (cgroupv2);
  - `getCpuQuota` -1, `getCpuShares` -1, `getEffectiveCpuSetCpus` and `getCpuSetCpus` null;
  - so it ends in the host branch (`getSystemCpuLoad0`, native);
  - three samples 500 ms apart: 0.5, 0.19, 0.21.

  The repository cache's `src.zip` files are Zulu JDK 8 trees, not JDK 25. Tests: the four
  `ResourceManagerTest` cases (`test_cpu_load_scheduling_*`, with a mocked provider as in Java)
  and `configure_resource_manager_warns_about_cpu_load_scheduling`
  (`blaze_exec/tests/resource_manager_test.rs`).

## Ruled not ported on 2026-12-12: the Skyframe memory dump and three `java.util.logging` paths

Category `jdk-internal`. Ruled by root on the server thread's table of its sites (decisions,
2026-12-12); the user may reverse it.

- **`dump --memory=…`** (`blaze_runtime` `dump.rs`). Java: `SkyframeMemoryDumper` measures the
  Java objects of the Skyframe graph (`RamUsageEstimator`, a traversal of the object graph) and
  prints their sizes. Blaze has no JVM heap to measure. The option fails as Java's own failures
  of this dump do: an ERROR `Cannot dump Skyframe memory: Blaze has no JVM heap to measure`,
  `DumpCommand` code `SKYFRAME_MEMORY_DUMP_FAILED`, exit 7; the other dumps asked for in the same
  command still run. Test: `dump_command_test.rs` `memory_dump_fails_without_a_jvm_heap`.
- **`SimpleLogHandler`'s formatter property** (`server_log.rs`). Java instantiates the
  `java.util.logging.Formatter` class named in the logging configuration by reflection. Blaze
  has no Java classes to load and keeps `SingleLineFormatter`.
- **`LogManager.readConfiguration` for other handler classes** (`server_log.rs`). Java
  instantiates every handler class named in the configuration by reflection. Blaze installs only
  `SimpleLogHandler` and skips other names.
- **`AbstractLogRecord.safeAppend`** (`server_log.rs`). When a publish fails after the log is
  open, Java logs an error record `LOGGING ERROR: <message>` with Flogger's description of the
  log site and its arguments (Java `toString`). Blaze writes no such record and prints the same
  two lines on stderr.

In the tree from the checkpoint after 57b (staged by the server thread on 2026-12-12).

## Ruled not ported on 2026-12-23: which entry leaves a full bounded cache

Bazel bounds three caches with its cache library's `maximumSize`: the file digest cache
(`DigestUtils.java`, `--cache_computed_file_digests`), the known output directories of
`ActionOutputDirectoryHelper`, and the feature configuration cache
(`CcToolchainFeatures.java:1225`, 10000 entries). The bound is ported and cited at each user,
on one type, `blaze_util::bounded_cache::BoundedCache` (sweep, landed 2026-12-23; twelve
`blaze_only_` tests). Which entry the library removes when a cache is full is its own inner
choice (an admission and eviction policy that is not part of any Bazel class); it is not
ported and nothing of that library is read. Blaze removes the least recently used entry.

Seen difference: only once a cache is full. From then on the hit, miss and eviction counts
that `CacheFileDigestsModule` writes to the server log (`CacheFileDigestsModule.java:68-76`)
can differ from Bazel's, and a different file may be digested again. An unbounded cache and
a cache that is not yet full count as the contract says. Build outputs do not depend on it.
