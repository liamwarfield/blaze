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
| 2026-12-04 | the profile's `Memory usage (Bazel)` counter and `minor GC` / `major GC` tasks (`MemoryProfiler`, `GarbageCollectionMetrics` feeding `Profiler`) | they report the JVM's heap usage and garbage collections | not written to the profile; every other task name of a default build's profile is ported | the profiler's JVM listeners (not ported) |
| 2026-12-04 | the tail of HotSpot's thread dump on SIGQUIT: the VM's own threads, `JNI global refs: N, weak refs: M`, the heap summary | they describe the JVM | not written; the dump holds the "Full thread dump" header and Blaze's threads, written as one critical section, and `Thread dump failed: <error>` if the collection fails | `jvm_signals.rs` |
| 2026-12-04 | Java stack traces in `--verbose_failures` messages of remote execution errors, and the JVM heap measurement in `GrpcCacheClientTest` (six Java tests of blaze_remote) | the frames and the heap are the JVM's | the message without `at` frames; the six tests are ignored with a pointer here | `crates/blaze_remote/tests` |
| 2026-12-04 | `StarlarkOS.getName`/`getArch` and the marker files' predeclared-input hash on systems other than Linux x86-64 (the JVM's `os.name`, `os.arch`) | Blaze is built for Linux x86-64 only | the two return `linux` and `amd64`, as the oracle on this platform; a build for another target fails at compile time | `crates/blaze_repo_rules/src/starlark/os.rs` |
| 2026-12-04 | the system-JDK fallback of the server javabase (`StartupOptions::GetServerJavabaseAndType`, step 3; `info java-home`) | it serves Bazel's distribution without a bundled JDK | `info java-home` returns `--server_javabase` if set, else the embedded JDK's path in the install base, as the oracle with an intact install base | `crates/blaze_runtime/src/commands/info/items.rs` |
| 2026-12-04 | remote analysis caching (`--experimental_remote_analysis_cache_mode=upload` or `download`; Skyframe value serialization and the frontier) | out of scope by the ruling of 2026-11-19, not a JVM matter: listed here so that every flag with a ruled behaviour is in one place | an option error on any build-like command: `--experimental_remote_analysis_cache_mode cannot be honoured in Blaze: remote analysis caching is not ported`, exit 2; `off` (the default) is accepted | `crates/blaze_sky_top` (`project.rs`, where Java evaluates the project file) |

## The suite functions that go with this list

Twenty functions of Bazel's integration suite test such code and are counted apart
(`NOT_APPLICABLE` in `scripts/upstream-tests/categories.py`, each with its reason; audit in
docs/reviews/2026-12-04-audit-harness-c.md).

## Tests ruled not applicable (2026-12-04)

From the audit of ignored tests at `2e043e0` (docs/reviews/2026-12-04-audit-ignored-tests.md,
section 4, where every row is listed with its Java lines). Such a test keeps its Java name and
is marked `#[ignore = "not applicable (root, 2026-12-04, <category>): <reason>"]`; the count of
ignored tests leaves these rows out and gives their number beside it.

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
