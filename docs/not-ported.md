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
| 2026-12-04 | `GenericTypeHelperTest` (Java reflection over generic types) | the Rust compiler checks what the helper inspects at run time | the test is not ported; a `// PORT: not applicable` line names it | `crates/blaze_options/tests/generic_type_helper_test.rs` |
| 2026-12-04 | the profile's `Memory usage (Bazel)` counter and `minor GC` / `major GC` tasks (`MemoryProfiler`, `GarbageCollectionMetrics` feeding `Profiler`); added 2026-12-13: the `Garbage Collector` lane and its tasks, written from the JVM's GC notification (`PostGCMemoryUseRecorder.java:194`, task `HANDLE_GC_NOTIFICATION`) | they report the JVM's heap usage and garbage collections | not written to the profile; every other task name of a default build's profile is ported | the profiler's JVM listeners (not ported) |
| 2026-12-04 | the tail of HotSpot's thread dump on SIGQUIT: the VM's own threads, `JNI global refs: N, weak refs: M`, the heap summary | they describe the JVM | not written; the dump holds the "Full thread dump" header and Blaze's threads, written as one critical section, and `Thread dump failed: <error>` if the collection fails | `crates/blaze_runtime/src/jvm_signals.rs` |
| 2026-12-04 | Java stack traces in `--verbose_failures` messages of remote execution errors, and the JVM heap measurement in `GrpcCacheClientTest` (six Java tests of blaze_remote) | the frames and the heap are the JVM's | the message without `at` frames; the six tests are ignored with a pointer here | `crates/blaze_remote/tests` |
| 2026-12-04 | `StarlarkOS.getName`/`getArch` and the marker files' predeclared-input hash on systems other than Linux x86-64 (the JVM's `os.name`, `os.arch`) | Blaze is built for Linux x86-64 only | the two return `linux` and `amd64`, as the oracle on this platform; a build for another target fails at compile time | `crates/blaze_repo_rules/src/starlark/os.rs` |
| 2026-12-04 | the system-JDK fallback of the server javabase (`StartupOptions::GetServerJavabaseAndType`, step 3; `info java-home`) | it serves Bazel's distribution without a bundled JDK | `info java-home` returns `--server_javabase` if set, else the embedded JDK's path in the install base, as the oracle with an intact install base | `crates/blaze_runtime/src/commands/info/items.rs` |
| 2026-12-04 | remote analysis caching (`--experimental_remote_analysis_cache_mode=upload` or `download`; Skyframe value serialization and the frontier) | out of scope by the ruling of 2026-11-19, not a JVM matter: listed here so that every flag with a ruled behaviour is in one place | an option error on any build-like command: `--experimental_remote_analysis_cache_mode cannot be honoured in Blaze: remote analysis caching is not ported`, exit 2; `off` (the default) is accepted | `crates/blaze_sky_top` (`project.rs`, where Java evaluates the project file) |
| 2026-12-12 | `--experimental_async_execution` (`BuildRequestOptions`; read by `QuiescingExecutorsImpl`, `DynamicExecutionModule`, `IncludeScanningModule`, `SkyframeActionExecutor`) | it runs actions on JVM virtual threads; Rust has no counterpart, and the flag changes how the command executes | an option error on every command whose options have the flag: `--experimental_async_execution cannot be honoured in Blaze: it runs actions on JVM virtual threads`, exit 2 (`Command.Code.OPTIONS_PARSE_FAILURE`); an earlier option error is reported instead; `false` (the default) is accepted | `crates/blaze_runtime/src/dispatcher.rs` (beside the `use_action_cache` read) |
| 2026-12-13 | `Facts.getIndex` (Facts.java:132): `ctx.facts[k]` for a key that is not in a module extension's facts | Bazel returns a raw Java null into the Starlark evaluator, a JVM accident and not a Starlark value: it prints as `null`, a local assigned it reads as unbound, `==` and `type()` crash the server with a NullPointerException (exit 37). Reproducing all seven recorded cases needs a compare on every write to a local slot of the interpreter, on its hottest path (size report `~/.cache/blaze/work/debugger-fix/facts-null/size-report.md`; oracle lines `~/.cache/blaze/work/server-5/staged/facts-null/ORACLE.txt`). `k in ctx.facts` and `ctx.facts.get(k)` are ported and are what a `.bzl` file uses to test for a key | A Starlark evaluation error at the index expression that names the key and this row (the module extension fails, exit 7); never a value | `crates/blaze_repo_rules/src/bzlmod/facts.rs`, `Facts::at` |
| 2026-12-13 | `UnixFileSystemTest.testInputStreamIsFileInputStream` and `testOutputStreamIsFileOutputStream` (UnixFileSystemTest.java:169/:176; tests only) | they assert the JVM class of the stream object (`isInstanceOf(FileInputStream.class)`); a Rust `Box<dyn Read + Send>` has no runtime class, and the Java callers that depend on the class (`DiskCacheClient.syncFile`, `LazyFileOutputStream.syncIfPossible`, `ChunkedBlobUploader`, `HttpCacheClient`) are ported by path | the two tests are kept as `#[ignore = "not applicable …"]` with their bodies' intent stated; the product has nothing to port | `crates/blaze_vfs/tests/unix_file_system_suite_test.rs` |
| 2026-12-13 | `remote/util/RxFutures` and `RxFuturesTest` (14 tests) | An adapter between two Java async libraries (RxJava `Completable`/`Single` and Guava `ListenableFuture`); the port's transfers are one kind of Rust future, so there is nothing to adapt | No adapter. The two behaviours the tests pin hold in the port and are tested there: cancelling the consumer cancels the source (`async_task_cache.rs` `Subscription::drop`, `http_cache_client.rs` `AbortOnDrop::drop`; tests `execute_dispose_cancelled`, `execute_dispose_when_multiple_subscriptions_cancelled`, `dropping_the_waiter_aborts_the_task`), and a cancelled source fails the consumer (`async_task_cache.rs` Aborted to `CancellationException`, `AbortOnDrop::poll`; tests `shutdown_now_cancel_in_progress_tasks`, `cancelled_task_is_interrupted`) | `crates/blaze_remote/src/util/rx_utils.rs:17` |
| 2026-12-13 | `remote/NativeSslTest` (1 test) | It asserts that netty-tcnative's JNI OpenSSL provider loads (`SslProvider.OPENSSL`); Blaze's TLS is rustls (decision of 2026-11-18), so there is no provider to load | No test; TLS behaviour is covered by the remote crates' own TLS tests | none (test only) |
| 2026-12-13 | `StarlarkProviderTest.schemafulProvider_optimizeField` (1 test) | It asserts only the storage form of a field: that a depset given to a schemaful provider is kept as its `NestedSet` (`isSameInstanceAs(depset.getSet())`, `StarlarkProvider.optimizeField`, StarlarkProvider.java:544 and :566-569). Blaze keeps the depset value itself; `getValue` re-wraps in Java, so no Starlark program can tell the two apart (Depset.java:161-165, :554, :559; oracle probe `~/.cache/blaze/work/server-5/empty-depset-oracle.txt`) | The test is kept as `#[ignore = "not applicable (root, 2026-12-13, storage form) …"]` in `blaze_packages starlark_defs/provider.rs`; `schemaful_provider_with_depset` is ported and passes | none (test only) |
| 2026-12-13 | JDK GSS/Kerberos proxy authentication (`sun.net.www.protocol.http.NegotiateAuthentication`, `spnego.NegotiatorImpl`; JDK 25.0.1; no Bazel class, no Bazel test) | Bazel hands the JDK only a user and password (`ProxyHelper`); a SPNEGO token comes from the JVM's own Kerberos machinery (ticket cache, JAAS configuration), which exists only in a JVM. Root's ruling, class C; the user may reverse it | `NegotiateAuthentication.isSupported` is always false: a `Negotiate` or `Kerberos` proxy challenge is skipped and the choice goes on to Digest, NTLM, Basic, as the oracle does without Kerberos credentials (recordings `https-407negotiate`, `https-407multi`, `http-407multi`). Difference: an oracle whose JVM has usable Kerberos credentials answers with a token where Blaze goes on to the next scheme | `crates/blaze_repo_fetch/src/downloader/jdk_http_auth.rs` `select_challenge`; tests `proxy_authentication_test.rs` `https_407negotiate`, `https_407multi`, `http_407multi` |
| 2026-12-13 | protobuf-java 33.4 `TextFormat` features without a Bazel caller: extension registries in text parsing (`TextFormat.merge`/`parse` and `Parser.merge` with an `ExtensionRegistry`, TextFormat.java:1834, :1848, :2119) and in printing (`Printer.usingExtensionRegistry`, :297); `TextFormatParseInfoTree` (`Parser.Builder.setParseInfoTreeBuilder`, :1983); the `java.util.logging` warnings of allow-unknown parsing (:2090, :2105). Nine `TextFormatTest` tests | No Bazel code reaches them: the three callers that parse text format (`PlatformUtils.java:132`, `Scrubber.java:76`, `InvocationPolicyParser.java:49`) pass no registry, no ParseInfoTree builder and no allow-unknown option; no caller that prints uses `usingExtensionRegistry`; every `ExtensionRegistry` use at the pin is the empty registry for binary parsing. Root's ruling, class C; the user may reverse it | The default path is ported and tested: a `[name]` field without a registry is an unknown extension (`test_parse_errors`, `test_parse_delimited_group_like_invalid_extension`), an unknown field is an error, an extension inside an `Any` payload prints as an unknown field. The nine tests stay `#[ignore = "not applicable (root, 2026-12-13, no Bazel caller): …"]` with stub bodies naming the Java test and line | `crates/blaze_protos/src/text_format.rs:837`; `crates/blaze_protos/tests/text_format_test.rs` |
| 2026-12-13 | Object.getClass() of a Starlark value whose Java class blaze_build_config cannot decide from the value: a provider instance other than struct() (StarlarkInfoWithSchema or StarlarkInfoNoSchema by its provider's schema; DefaultInfo and OutputGroupInfo instances by contents), a Provider other than struct (17 classes), a transition (5), a rule (2); types-probe/types.tsv, 73 oracle rows | The class is named only in the first line of a JVM ClassCastException, which Bazel 9.3.2 throws when a transition writes such an object into --experimental_bytecode_optimizers (JavaConfiguration.<init>, JavaConfiguration.java:142/:143) and then crashes with exit 37; the crash's stack trace is already ruled not applicable (jvm, 2026-12-04); naming the class would need a Java class registry through five crates (root, 2026-12-13). | Crashes at the same place with exit 37 and the same message shape, 'class <X> cannot be cast to class <T> (<X> and <T> are in unnamed module of loader 'app')', where <X> is the marker '<Starlark value of type '<type>'; Java class not applicable>' (every candidate class is in the app loader's unnamed module, so the module clause is exact). Where the value decides the class, Blaze names it: struct() instances (StarlarkInfoNoSchema, or StarlarkInfoWithMessage with a custom message), the struct provider (StructProvider), a list (MutableStarlarkList), and the one-class types of blaze_util::java_class. A list made immutable by a builtin, such as "ab".elems(), is named MutableStarlarkList where Java names its immutable list class (RegularImmutableStarlarkList in types-probe/types.tsv string_elems; also ImmutableSingletonStarlarkList, LazyImmutableStarlarkList); the class is not kept once the value is frozen (root, 2026-12-13: a ruled deviation in a crash line). | crates/blaze_build_config/src/starlark_transition.rs java_class_name (via function_transition_util.rs erased map key/value); read at crates/blaze_build_config/src/fragments/java_configuration.rs JavaConfiguration::new |
| 2026-12-13 | SpawnIncludeScanner (remote include extraction: grep-includes run as a spawn; SpawnIncludeScanner.java, IncludeParser.extractInclusions remote branch IncludeParser.java:871, IncludeParser.processIncludes, LocalOutputService.isLocalOnly); reached only when CcToolchainInfo carries grep_includes | inside Google: in Bazel the tool is always null. rules_cc cc_toolchain.bzl:78-80 sets grep_includes only `if not semantics.is_bazel`; the builtins' semantics.bzl:67 gives `_grep_includes` no default; the only other way is rules_cc's CcToolchainInfo constructor (cc_toolchain_info.bzl:90/:144), documented "INTERNAL API, DO NOT USE!" (root, 2026-12-13) | When grep_includes is set and SpawnIncludeScanner.shouldParseRemotely would be true (a file over --experimental_remote_include_extraction_size_threshold, default 1000000 bytes, or one that cannot be statted; every file under a known root with the threshold 0), the C++ compile action fails with the error `grep_includes cannot be honoured in Blaze: remote include extraction (SpawnIncludeScanner) is not available`, a UserExecException with FailureDetail Spawn.Code.NO_USABLE_STRATEGY_FOUND (exit code 1, a build failure); the same failure, after Java's rate-limited warning `Falling back on remote parsing of <path> (cause <message>)`, when grep_includes is set and reading the file fails (IncludeParser.java:893-910). Java has no failure here; the code is Blaze's choice (root, 2026-12-13) because the spawn Java would run has no strategy in Blaze. Otherwise the include scanner parses the file locally, as Java does. --experimental_inmemory_dotincludes_files and --experimental_remote_include_extraction_size_threshold are accepted without a message: their only effect is on this path, and Bazel gives none when grep_includes is null | crates/blaze_rules/src/includescanning/include_parser.rs (IncludeParser::extract_inclusions_from_file); crates/blaze_rules/src/includescanning/mod.rs (PORT lines); crates/blaze_exec/src/exec/symlink_tree_strategy.rs:55 (isLocalOnly) |
| 2026-12-13 | ActionConcurrencyMeter.handleNotification (src/main/java/com/google/devtools/build/lib/actions/ActionConcurrencyMeter.java:190), with the listener registration of ActionConcurrencyMeter.<init> (:112-116) and its removal in stop (:123-131) | It is the JVM's garbage-collection notification (GarbageCollectionNotificationInfo, MemoryMXBean heap usage): a heuristic that lets more actions start than minActiveAction when the last GC freed enough heap per action. Blaze has no garbage collector to listen to. And no valid input reaches it: only a meter with minActiveAction < maxActiveAction registers the listener, which only --experimental_async_execution makes (SkyframeActionExecutor.java:374-377), an option error in Blaze's dispatcher (docs/not-ported.md 2026-12-12). | The meter is ported with minActiveAction = maxActiveAction = --jobs, where Java's meter behaves as a Semaphore of --jobs permits (ActionConcurrencyMeter.java:71-72); a meter with min < max is unreachable! in ActionConcurrencyMeter::new, and handleNotification is a skip line. | crates/blaze_sky_exec/src/action_concurrency_meter.rs (the skip line above the struct; ActionConcurrencyMeter::new) |
| 2026-12-13 | A `StarlarkSemantics` value stored under a key that no option declares: `ConsistencyTest.canGetBuilderFromInstance` (src/test/java/com/google/devtools/build/lib/packages/semantics/ConsistencyTest.java:112), `DEFAULT.toBuilder().setBool("-test", true)` (net/starlark/java/eval/StarlarkSemantics.java:163 `Builder.setBool`, :74 `getBool`) | No Bazel code reaches it. Java keeps the semantics as a map from any string key; `blaze_starlark::StarlarkSemantics` is a typed struct with one field per declared key (the interpreter is starlark-rust by the user's decision). Every `StarlarkSemantics` `setBool` caller under src/main/java at the pin passes a declared constant: `BuildLanguageOptions.java:893-993` (55 calls, none with a string literal) and `bzlmod/FactsAdapter.java:41`; `BuildLanguageInfoItem.java:178` is a proto builder. No `getBool("literal")` exists. Greps re-run by root 2026-12-13. Not covered by this row: the typed key set by `PathMapper.java:72` (`PathMapperConstants.SEMANTICS_KEY`), a separate question. | Reading an undeclared key is ported and gives the prefix's default as Java does (`blaze_starlark` `semantics.rs` `get_bool_key`, `get_generic`); storing one cannot be expressed. The test stays `#[ignore]` citing this row. | `crates/blaze_optdefs/src/command/build_language_options.rs` `can_get_builder_from_instance` |
| 2026-12-13 | A connectivity status other than OK in `BuildEventServiceModule`: the three non-OK branches (buildeventservice/BuildEventServiceModule.java:242-247 `waitForPreviousInvocation`, :365-367 `beforeCommand`, :764-769 `createBesTransport`) and `BazelBuildEventServiceModuleTest.testConnectivityFailureDisablesBesStreaming` (test :271) | Another product's module. `BuildEventServiceModule.java:342-345` takes the first module that implements `ConnectivityStatusProvider`; under src/main/java the only implementor is `network/NoOpConnectivityModule.java:23` (registered `bazel/Bazel.java:79`), whose `getStatus` (:26) always returns OK. The test reaches the branches only through its own `FailingConnectivityStatusProvider` (test :272-281). Greps re-run by root 2026-12-13. | The always-OK answer is folded in: no status check, the three branches and their two warning texts are absent (`blaze_runtime` `bazel_modules.rs:1948-1955` PORT note; `commands/bep.rs:1473`, :1663-1666; `blaze_bes` `module.rs:372`). The test stays `#[ignore]` citing this row. | `crates/blaze_runtime/src/commands/bep.rs` (the test at :3930), `crates/blaze_bes/src/module.rs:372` |
| 2026-12-13 | `BlazeService` as an options supplier: `BlazeRuntime.getOptionsSuppliers` concatenating services after modules (runtime/BlazeRuntime.java:578-579), the `BlazeService` interface (runtime/BlazeService.java:31), and `BlazeRuntimeTest.returnsBothModulesAndServicesAsOptionsSuppliers` (test :339) | Another product's extension point. `bazel/Bazel.java:106` sets `BAZEL_SERVICES = ImmutableList.of()` and passes it to `BlazeRuntime.main` (:110); under src/main/java no class implements or instantiates `BlazeService`. The test makes its own anonymous service (test :341). Greps re-run by root 2026-12-13. | The options suppliers are the modules, as in every Bazel run; services are skipped with a PORT note (`blaze_runtime` `bazel_modules.rs:63-64`). The test stays `#[ignore]` citing this row. | `crates/blaze_runtime/src/runtime.rs` (the test at :1658) |
| 2026-12-13 | A `PackageOverheadEstimator` other than the no-op: `BlazeModule.getPackageOverheadEstimator` (runtime/BlazeModule.java:428, returns null), the choice in `BlazeRuntime` (runtime/BlazeRuntime.java:1899-1909), and `PackageFunctionTest.testPackageOverheadPassedToValidationLogic` (src/test/java/com/google/devtools/build/lib/skyframe/PackageFunctionTest.java:428, with its Mockito mock at :132/:188) | Another product's extension point. Under src/main/java nothing implements `PackageOverheadEstimator` and no module overrides `getPackageOverheadEstimator`, so the runtime always falls back to `NOOP_ESTIMATOR` (packages/PackageOverheadEstimator.java:28, `OptionalLong.empty()`). The test gets a non-empty overhead only from its own mock. Greps re-run by root 2026-12-13. | The estimator is skipped as default-only (`blaze_runtime` `module.rs:59` PORT note); a package's overhead is always empty, as in every Bazel run. The test stays ignored citing this row. | `crates/blaze_sky_loading/src/tests/package_function_test.rs:2335` |
| 2026-12-13 | `JavaStarlarkCommon.printableType` given a native `JavaInfo`: `JavaStarlarkApiTest.testNativeJavaInfoPrintableType_isJavaInfo` (src/test/java/com/google/devtools/build/lib/rules/java/JavaStarlarkApiTest.java:1929), which passes `JavaInfo.EMPTY_JAVA_INFO_FOR_TESTING` to the `NativeInfo` arm (rules/java/JavaStarlarkCommon.java:376) | No product input. The only class `JavaInfo` at the pin is the test class src/test/java/.../rules/java/JavaInfo.java (:63 `extends NativeInfo`, `getProvider()` :273); src/main/java has none, since `JavaInfo` is Starlark-defined (rules_java) and takes the first arm. `printableType`'s only caller is `checkProviderInstances` (:364), which gets Starlark values. Checked by root 2026-12-13 (file listing and grep). | The `NativeInfo` arm itself is ported (`blaze_rules` `java/java_starlark_common.rs:265-268`, the builtin key's name). The test-side `JavaInfo` in `blaze_sky_top/src/testing/java/` is a plain Rust value, not a Starlark value; no value type is made for this one test. The test stays `#[ignore]` citing this row. | `crates/blaze_sky_top/src/tests/java_starlark_api_test.rs` `test_native_java_info_printable_type_is_java_info` |
| 2026-12-13 | `ProgressInputStream` given a locale other than the root locale (`ProgressInputStreamTest.bufferReadsAfterInterval_inGermany_usesPeriodAsSeparator`) | the class formats its byte count with the `Locale` it is given (`ProgressInputStream.java:145`, `%,d`); its only caller passes the JVM's default (`HttpDownloader.java:58`, `:292`), and Bazel's client always starts the server in the root locale (`src/main/cpp/blaze.cc:436-438`, `-Duser.country= -Duser.language= -Duser.variant=`), whatever the user's environment says. Another locale would need the JDK's locale data and can be given only by the Java test | formats with `,` as the grouping separator, which is the root locale's; the function takes no locale | `crates/blaze_repo_fetch/tests/progress_input_stream_test.rs` `buffer_reads_after_interval_in_germany_uses_period_as_separator` (ignored, cites this row) |
| 2026-12-13 | the client's `blaze_util::ReadFile(path, void* data, size_t size)` overloads (`FileTest.TestReadFileIntoBuffer`, `src/test/cpp/util/file_test.cc:93`) | no caller in Bazel: every `ReadFile(` call in `src/main/cpp` outside `util/` passes a `std::string*` (`archive_utils.cc:151`, `blaze.cc:848`, `:1106`, `:1426`, `:1764`, `blaze_util_linux.cc:166`, `:220`, `rc_file.cc:263`); inside `util/` the `void*` overloads are only declared, defined and forwarded (`file_platform.h:96-97`, `file_posix.cc:290-300`). The overload exists only for its own test | not written; the `std::string*` forms are ported | `crates/blaze_client/tests/util_test.rs` `test_read_file_into_buffer` (ignored, cites this row) |
| 2026-12-13 | the `stack_trace` entries of each cause in a crash's failure detail (`CrashFailureDetails.getThrowable`, `CrashFailureDetails.java:117`, `:127-132`: `StackTraceElement.toString()` of the deepest frames; `failure_details.proto` `Throwable.stack_trace`) | the entries are Java stack trace elements (`<class>.<method>(<file>:<line>)`); Blaze's crashes are Rust panics, and a Rust backtrace has no such form. The file is written for outside tools (`--failure_detail_out`, default `<output_base>/failure_detail.rawproto`; the client only passes the flag, `src/main/cpp/blaze.cc:524-527`); Bazel's client never reads it and prints the response's failure detail only under `--client_debug` (`blaze.cc:2198-2200`) | `stack_trace` is left empty; `throwable_class` and `message` of each cause are filled as Java fills them (server thread's comparison of the option-converter crash: every other field equal, 25 entries on the oracle, 0 on Blaze). Not covered by this row: the number of causes and the joined top message of a crash with a cause chain, where Blaze differs today and is being fixed | `crates/blaze_runtime/src/bugreport.rs`, the PORT note at `CrashFailureDetails.forThrowable` |
| 2026-12-13 | JDK networking paths selected only by a JVM system property: `ntlm.version` = `LM`, `NTLM`, `LM/NTLM` or `NTLM2` (NTLMv1, which needs DES; `com/sun/security/ntlm/NTLM.java:65`, JDK 25.0.1); `http.auth.digest.reEnabledAlgorithms` (MD5 and SHA-1 for proxy Digest; `DigestAuthentication.java:646`, `:663`) | each can be set only as a system property of the server's JVM (`--host_jvm_args=-D…`, `JAVA_TOOL_OPTIONS`, `JDK_JAVA_OPTIONS`); Blaze's server is not a JVM and takes none of them (`crates/blaze/src/main.rs`, the PORT note at `server_args`), and Bazel itself never sets them (no occurrence of any of the three names, nor of `http.auth.ntlm.domain` or `jdk.ntlm.cache`, in the pinned source: root's grep over `*.java`, `*.cc`, `*.h`, `*.sh`, `*.bzl`). The ruling falls if `-D` forwarding into the downloader's property table is ever added | the JDK defaults are what is ported and recorded: LMv2/NTLMv2, Digest with MD5 and SHA-1 disabled, SOCKS5; `http.auth.ntlm.domain` and `jdk.ntlm.cache` always have their defaults (empty domain, cache on). The two sites fail loudly if a test sets the property. Corrected 2026-12-13 14:50: `socksProxyVersion=4` stood in this row and is taken out; SOCKS4 is ported whole, the unresolved target name included (`SocksSocketImpl.java:335`, the same `UnknownHostException` with an empty message as `:354`), and tested through the test's property seam | `crates/blaze_repo_fetch/src/downloader/jdk_http_auth.rs` (`ntlm_version`, `message_digest`); proposal in `~/.cache/blaze/work/remote-9/not-applicable.tsv` |
| 2026-12-13 | The JVM's line for an uncaught exception of a shutdown hook's thread when no default handler is set: the name of the unnamed hook thread (`new Thread(runnable)` at SingleplexWorker.java:155, WorkerMultiplexer.java:220, VirtualCgroup.java:94, ShutdownHooks.java:34; named by java/lang/Thread.java:711/:1067 from a JVM-wide counter, JDK 25.0.2) and the stack trace after it (java/lang/ThreadGroup.java:578-579) | The JVM's counter also counts every other unnamed thread the JVM and Bazel made before the hook's thread, which Blaze does not make, so the number cannot be reproduced. A Rust panic has no Java stack frames. In the product the line is not printed at all: every entry point installs the default handler before a command runs (BlazeRuntime.java:1611; blaze_runtime runtime.rs:391, :635, :810), so only tests reach it (root, 2026-12-13). | Prints `Exception in thread "Thread-<n>" <message>`: the JVM's first line, where n comes from one process-wide counter from 0 (a port of Thread.ThreadNumbering) drawn when the hook is registered, so it is smaller than the JVM's number; the stack frames are not printed. | crates/blaze_exec/src/worker/shutdown_hooks.rs (gen_thread_name, add_shutdown_hook, report_hook_panic_in, uncaught_exception_line) |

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
| `jdk-cgroup` | 5 | Tests of HotSpot's `CgroupController::read_numerical_key_value`, which no code Bazel reaches calls. |
| `jvm` | 65 | The Java object model has no counterpart: `null` arguments, object identity and interning, `hashCode`, reflection and class inheritance of options classes, exception class checks at run time, JVM heap and `OutOfMemoryError`, stack trace elements and cause chains, JVM system properties, virtual threads, the class path, `ServiceLoader`. Eleven of the 76 proposed were refused and stay unported code (listed in the decisions entry of the same day). |
| `dead at the pin` | 20 | The product code under test has no caller in `src/main/java`: `TreeArtifactValue.MultiBuilder` (7), `RuleClass.Builder.setOutputFileKind` (4; `RuleClass.java:1517`), generated traversal roots (9; the only `isRootGenerated` is `ArtifactFunction.java:598`, which returns false). |
| `package-loader` | 18 | `lib/skyframe/packages` (`AbstractPackageLoader`, `BazelPackageLoader`): a library for other tools; nothing in the Bazel binary depends on it (its only users are its own tester and the `srcs` filegroups). The package is not ported. |

Where the working tree already runs a test that was proposed here, the port stands.

State of the `jvm` category on 2026-12-13 (the sweep thread's read of the tree at `a30e3047`
plus the working tree; table `~/.cache/blaze/work/sweep-2/reports/jvm-now-run.tsv`): of the 65
accepted, 5 have since been ported and run (`shares_common_tail`; the two
`schemaful_provider_with_depset_*` tests; `remove_package_node_not_present_in_graph` and
`remove_package_node_no_value_weak_intern_labels_no_crash`), so 60 are not applicable today.
The 65 in the table is the count at the ruling and is kept as such.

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
