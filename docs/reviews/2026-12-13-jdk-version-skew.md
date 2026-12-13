# JDK version skew audit, 2026-12-13

Role: read-only reviewer (AGENTS.md, "Reviewers"). Model: Fable 5.2.

Question: Bazel 9.3.2 runs on its embedded JDK 25.0.2. Which ports of JDK library code in the
tree were written from the source of an older JDK, and does the JDK code they follow differ in
JDK 25 in a way that changes the ported behaviour?

## What was read

- Tree: the working tree as it stood between Sun Dec 13 09:57:15 MST 2026 and Sun Dec 13
  10:09:42 MST 2026 (both from `date`). `git rev-parse HEAD` was `f13d9312` at the start and
  `1f5b837b` at the end (root committed one tools change in between). None of the files named in
  the findings differs between those two commits. Two of them have uncommitted changes, which I
  read as they are: `crates/blaze_util/src/concurrent/fork_join_pool.rs` and
  `crates/blaze_protos/src/text_format.rs`.
- JDK 25 source: Zulu 25.0.1+8, `lib/src.zip` at
  `~/.cache/blaze/repo-cache/contents/1c5353764a58…/71d2e711…/lib/src.zip` (it is under
  `repo-cache`, not under `upstream-tests/repo-cache` as the brief said). The oracle's JDK is
  25.0.2+10 and ships no source. 25.0.1 is the nearest source on disk, so every source claim
  below is a claim about 25.0.1.
- Older sources compared: Zulu 8u472, Temurin 11.0.28, Zulu 11.0.29, the system's Temurin
  11.0.33.1 (`/usr/lib/jvm/java-11-temurin-jdk`), Zulu 17.0.17, Temurin 21.0.8, Zulu 21.0.9.
- Extracts (modules `java.base`, `java.logging`, `java.xml`, `java.management`,
  `jdk.management` of each version), my tools and their outputs are in
  `~/.cache/blaze/work/jdk-skew-audit/` (674 MB, left in place). No JDK source text is copied
  into this report or the repository.
- No Cargo, no edits, no network, no Bazel or Blaze server.

### A choice I made: one small probe on the oracle's JDK

Source reading of 25.0.1 gave six claims that decide the ranks below. Because the oracle is
25.0.2, I checked them on the oracle's own runtime with two small Java programs
(`probe/src/SkewProbe.java`, `probe/src/HexProbe.java` in my work directory, compiled with the
system's JDK 11 `javac`, run with
`~/.cache/blaze/oracle-out/ur/install/58cf…/embedded_tools/jdk/bin/java -Xmx64m` under
`systemd-run --user --collect --wait -p MemoryMax=1G`, about one second each, and once more on
the system's JDK 11 for contrast). Before running I checked `systemctl --user list-units
'root-*'`: only `root-tree-watch` was active, no guard or suite unit. Outputs:
`probe/out-jdk.txt`, `probe/hex-jdk.txt` (oracle, `java.runtime.version=25.0.2+10-LTS`) and
`probe/out-java-11-temurin-jdk.txt`, `probe/hex-java-11-temurin-jdk.txt`. The brief allowed
small scripts and named a probe on the oracle's JDK as the stronger evidence; it did not ask for
one. If root does not want this kind of probe from a reviewer, the source evidence stands on its
own for each finding.

## Archives

39 `src.zip` files found by `find ~/.cache/blaze/repo-cache/contents
~/.cache/blaze/upstream-tests/repo-cache -maxdepth 4 -name src.zip`, plus the system archive.
Version from the `release` file beside the archive (JDK 8) or one level up (`lib/src.zip`).
The full list with sizes is `archives.txt` in my work directory.

| Version | Vendor | Platform | Path |
|---|---|---|---|
| 1.8.0_292 | AdoptOpenJDK | Linux s390x | `~/.cache/blaze/repo-cache/contents/4a227d74036f…/fdbf9e10…/src.zip` |
| 1.8.0_472 | Azul | Darwin aarch64 | `~/.cache/blaze/repo-cache/contents/1ee01153c973…/387883a8…/src.zip` |
| 1.8.0_472 | Azul | Darwin x86_64 | `~/.cache/blaze/repo-cache/contents/5f66635a1b8c…/529407cf…/src.zip` |
| 1.8.0_472 | Azul | Linux aarch64 | `~/.cache/blaze/repo-cache/contents/2ed6caced3a3…/ffdd444d…/src.zip` |
| 1.8.0_472 | Azul | Linux amd64 | `~/.cache/blaze/repo-cache/contents/d87191bed852…/a680ac3e…/src.zip` |
| 1.8.0_472 | Azul | Linux amd64 | `~/.cache/blaze/upstream-tests/repo-cache/contents/d87191bed852…/92b5582f…/src.zip` (extracted as `8u472`) |
| 1.8.0_472 | Azul | Windows amd64 | `~/.cache/blaze/repo-cache/contents/9372e192b772…/0f95cc48…/src.zip` |
| 11.0.28 | Temurin | Linux ppc64le | `~/.cache/blaze/repo-cache/contents/4210596eca36…/5bf90979…/lib/src.zip` |
| 11.0.28 | Temurin | Linux s390x | `~/.cache/blaze/repo-cache/contents/a7441f444ec0…/88f82a9e…/lib/src.zip` (extracted as `11.0.28`) |
| 11.0.28 | Microsoft | Windows aarch64 | `~/.cache/blaze/repo-cache/contents/123f5b968301…/f577f042…/lib/src.zip` |
| 11.0.29 | Azul | Linux aarch64 | `~/.cache/blaze/repo-cache/contents/5ec848343f29…/e99fc543…/lib/src.zip` |
| 11.0.29 | Azul | Linux x86_64 | `~/.cache/blaze/repo-cache/contents/0138462ff956…/206d2c9f…/lib/src.zip` |
| 11.0.29 | Azul | Linux x86_64 | `~/.cache/blaze/repo-cache/contents/33359a2f7390…/8509ca1e…/lib/src.zip` |
| 11.0.29 | Azul | Linux x86_64 | `~/.cache/blaze/repo-cache/contents/509708051593…/a668d1ae…/lib/src.zip` (extracted as `11.0.29`) |
| 11.0.29 | Azul | Windows x86_64 | `~/.cache/blaze/repo-cache/contents/b7057b362cc3…/fdb0b266…/lib/src.zip` |
| 11.0.32 | Azul | Linux x86_64 | `~/.cache/blaze/repo-cache/contents/77407a83781d…/840c222d…/lib/src.zip` |
| 11.0.33.1 | Temurin | Linux x86_64 | `/usr/lib/jvm/java-11-temurin-jdk/lib/src.zip` (extracted as `11.0.33`) |
| 17.0.16 | Temurin | Linux ppc64le | `~/.cache/blaze/repo-cache/contents/4dcd572e6dda…/be3ff889…/lib/src.zip` |
| 17.0.16 | Temurin | Linux s390x | `~/.cache/blaze/repo-cache/contents/78d4d0c01459…/d5f22c82…/lib/src.zip` |
| 17.0.17 | Azul | Linux aarch64 | `~/.cache/blaze/repo-cache/contents/2aac9c218c6a…/98bc36c7…/lib/src.zip` |
| 17.0.17 | Azul | Linux x86_64 | `~/.cache/blaze/repo-cache/contents/012ad7a8d78f…/59b69575…/lib/src.zip` (extracted as `17.0.17`) |
| 17.0.17 | Azul | Windows aarch64 | `~/.cache/blaze/repo-cache/contents/f004da62bb1e…/0dfc92bd…/lib/src.zip` |
| 17.0.17 | Azul | Windows x86_64 | `~/.cache/blaze/repo-cache/contents/a006156cbc99…/c20b637f…/lib/src.zip` |
| 21.0.8 | Temurin | Linux ppc64le | `~/.cache/blaze/repo-cache/contents/413fc1049c64…/cf1fc7c9…/lib/src.zip` |
| 21.0.8 | Temurin | Linux riscv64 | `~/.cache/blaze/repo-cache/contents/104a4a945ca6…/eb4d7fe3…/lib/src.zip` |
| 21.0.8 | Temurin | Linux s390x | `~/.cache/blaze/repo-cache/contents/f47e5b0bb1d8…/f9081708…/lib/src.zip` (extracted as `21.0.8`) |
| 21.0.9 | Azul | Linux aarch64 | `~/.cache/blaze/repo-cache/contents/31f63b39b13e…/4b268655…/lib/src.zip` |
| 21.0.9 | Azul | Linux x86_64 | `~/.cache/blaze/repo-cache/contents/ae197fcfe1ad…/eb1afe88…/lib/src.zip` |
| 21.0.9 | Azul | Linux x86_64 | `~/.cache/blaze/repo-cache/contents/cb4f96412b90…/57ebac45…/lib/src.zip` (extracted as `21.0.9`) |
| 21.0.9 | Azul | Windows aarch64 | `~/.cache/blaze/repo-cache/contents/552977377aa3…/c5fe82b8…/lib/src.zip` |
| 21.0.9 | Azul | Windows x86_64 | `~/.cache/blaze/repo-cache/contents/244ad75a674d…/b1adad30…/lib/src.zip` |
| 25.0.1 | Azul | Linux aarch64 | `~/.cache/blaze/repo-cache/contents/1918a59d598a…/b97de060…/lib/src.zip` |
| 25.0.1 | Azul | Linux x86_64 | `~/.cache/blaze/repo-cache/contents/0ecee34fedf7…/1e12b3f6…/lib/src.zip` |
| 25.0.1 | Azul | Linux x86_64 | `~/.cache/blaze/repo-cache/contents/1c5353764a58…/71d2e711…/lib/src.zip` (extracted as `25.0.1`) |
| 25.0.1 | Azul | Linux x86_64 | `~/.cache/blaze/repo-cache/contents/56b319b5a6be…/5235c643…/lib/src.zip` |
| 25.0.1 | Azul | Linux x86_64 | `~/.cache/blaze/repo-cache/contents/94d889487bc8…/9362572b…/lib/src.zip` |
| 25.0.1 | Azul | Windows aarch64 | `~/.cache/blaze/repo-cache/contents/75159bdc9f12…/0082ae91…/lib/src.zip` |
| 25.0.1 | Azul | Windows x86_64 | `~/.cache/blaze/repo-cache/contents/a0e765ac262c…/ab85e4d5…/lib/src.zip` |
| 25.0.4 | Azul | Linux x86_64 | `~/.cache/blaze/repo-cache/contents/be9d1f488b48…/93b8e61b…/lib/src.zip` |

Notes. There is a 25.0.4 archive on disk; it is newer than the oracle and I did not use it. The
second 25.0.1 archive root named (`…/proguard.runfiles/rules_java++toolchains+remotejdk25_linux/lib/src.zip`)
was not found by my search and was not compared separately. Temurin 21.0.8 and Zulu 21.0.9 differ in
`GZIPInputStream.readTrailer` and one `Formatter` method; where a port says "JDK 21" I compared
21.0.9 and checked 21.0.8 where it mattered.

## Method

1. Inventory: `rg` over `crates/**/*.rs` (there is no `vendor/` directory) for version words
   and JDK class paths: 348 lines naming a JDK version or JDK internals (`mentions.txt`), 543
   lines citing a JDK source path, in about 150 Rust files (`classpaths.txt`).
2. `tools/cites.py`: for each cited `File.java:line Class.method`, whether that method's name
   stands at that line in each version. This shows which version a port was really written from,
   whatever its comment says (`cites-out.txt`).
3. `tools/methtab.py` and `tools/mdiff.py`: for each cited (file, method), the method bodies of
   8u472, 11.0.28, 17.0.17 and 21.0.9 against 25.0.1, comments stripped and whitespace collapsed
   (`methtab-out.txt`, 504 rows; 363 are identical between 21.0.9 and 25.0.1). Overloads of one
   name are compared together, so a "differs" row can come from an overload the port does not
   use; I read the diff for every row I rank.
4. For each difference: read the Rust, decide whether it follows the old or the new behaviour,
   look for a test pinned by the oracle, look for callers.

## Inventory: sites that cite or follow an older JDK

"Fit" is the line-number fit of step 2 (matching citations / citations with a line number).

| Rust site | JDK class, methods | Cited | Compared | Result |
|---|---|---|---|---|
| `blaze_exec/src/analysis/actions/build_info_file_write_action.rs:128-158` | `HashMap.putMapEntries` (table size of `putAll` into an empty map) | none | 11.0.33, 21.0.9, 25.0.1; oracle probe | **Differs: F1 (S1)**. The formula is the one of JDK 18 and older |
| `blaze_bzlmod_model/src/java_uri.rs` (whole file; tests at :251 say "JDK 21") | `java.net.URI` parser, `URISyntaxException.getMessage` | JDK 21 | 21.0.9, 25.0.1; oracle probe | **Differs: F2 (S1)** |
| `blaze_repo_fetch/src/uri.rs:46-59, 204-353` | same | JDK 25 for the test values | 21.0.9, 25.0.1; oracle probe | **Differs: F2 (S1)**; the JDK 25 test rows have no doubled, leading or trailing space |
| `blaze_bzlmod_model/src/vendor_manager.rs:172-210` | `URLDecoder.decode` | none | 21.0.9, 25.0.1; oracle probe | **Differs: F3 (S1, narrow)** |
| `blaze_actions/src/analysis/actions/java_formatter.rs` | `java.util.Formatter`: `parse`, `FormatSpecifier`, `Flags`, `Conversion`, string printing | JDK 21 (fit: 21 38/38, 25 3/38) | 21.0.8, 21.0.9, 25.0.1; oracle probe | Parser differs: **F4 (S2)**. Printing, checks, flags, `toString` identical |
| `blaze_shell/src/java_file.rs:14-60, 150-162` | `UnixFileSystem.normalize`, `resolve`; `File.exists`, `delete` | JDK 21 | 21.0.9, 25.0.1; oracle probe | `normalize`, `resolve`, `File` constructors, `getParent`, `getName`, `isAbsolute`, `getAbsolutePath` identical. `exists`/`delete` of an empty path differ: **F5 (S2)** |
| `blaze_util/src/concurrent/fork_join_pool.rs:562-567, 624-640, 762-770` and module text | `ForkJoinPool`, `ForkJoinWorkerThread`, `ForkJoinTask` | "JDK 11 src.zip" | 11.0.33, 25.0.1; oracle probe | See the section below: **F6 (S2)**, **F7 (S2)**, rest holds |
| `blaze_remote/src/util/thread_pool_executor.rs:16, 41, 61, 115, 140` | `ThreadPoolExecutor.<init>`, `setCorePoolSize`, `setMaximumPoolSize` | none | 21.0.9, 25.0.1 | JDK 25 gives these `IllegalArgumentException`s messages: **F8 (S2)** |
| `blaze_remote/src/authandtls/jdk_server_cert_verifier.rs:521-720` | `HostnameChecker.matchDNS`, `isMatched`, `isIpAddress`; `X500Name.findMostSpecificAttribute`; `DerInputStream`, `DerInputBuffer` | JDK 11 | 11.0.33, 25.0.1 | `matchDNS`, `findMostSpecificAttribute`, `getCommonName` identical. `isMatched` differs for TLS wildcards and `DerInputBuffer` no longer exists, both behind declared stricter deviations pinned by oracle fixtures: F9 (S4) |
| `blaze_shell/src/java_process.rs` | `ProcessBuilder.start`, `environment`; `ProcessImpl.start`, `waitFor`, `destroy`; `ProcessEnvironment` | JDK 21 | 21.0.9, 25.0.1 | Identical apart from removed security-manager checks and a warning printed only with `-Djdk.lang.Process.launchMechanism=VFORK`. Stale version word (S4). The native half (`childproc.c`) is not in any `src.zip`: not covered |
| `blaze_actions/src/analysis/actions/file_write_action.rs:468-545` | `GZIPInputStream.readHeader`, `readUByte`, `readUShort`, `skipBytes`; `GZIPOutputStream` header and trailer | JDK 21 | 21.0.8, 21.0.9, 25.0.1 | Identical in 21.0.9 and 25.0.1. 21.0.8 differs in `readTrailer` only (handling of bytes after the trailer). `writeTrailer` now takes the size from `getBytesRead`, same value modulo 2^32. Tests at :764 are from JDK 25. S4 |
| `blaze_bep/src/buildeventstream/build_event_context.rs:73-116` | `URI.quote`, `appendEscape`, `appendEncoded`, `match`; `Character.isSpaceChar`, `isISOControl` | JDK 21 | 21.0.9, 25.0.1 | Identical. S4 |
| `blaze_protos/src/text_format.rs:106, 1874, 1912` | `NumberFormatException.forInputString(s, radix)`, `BigInteger(String, int)` | JDK 21 | 21.0.9, 25.0.1 | Identical (17 to 25). S4 |
| `blaze_protos/src/json.rs:1516` | `Double.toString` (`DoubleToDecimal`) | "JDK 25 (same as 21)" | 21.0.9, 25.0.1 | Same algorithm, rewritten to write into a caller's buffer. Closed |
| `blaze_bzlmod_model/src/index_registry.rs:924-944` | `Character.isWhitespace`, `String.isBlank` | JDK 21 probe | data, not source | The set of space separators did not change between the Unicode versions of JDK 21 and 25. S4 |
| `blaze_exec/src/exec/test_xml_output_parser.rs:379`, `blaze_optdefs/src/common/resource_converter.rs:353`, `blaze_protos/src/text_format.rs:2072` | `FloatingDecimal.parseHexString` | none ("JDK") | 21.0.9, 25.0.1; oracle probe | The method is gone in 25 (hexadecimal parsing moved into `readJavaFormatString`). 41 edge inputs give the same `float` and `double` bits on the oracle's 25.0.2 and on 11. Only one error text differs (two points in the significand), and none of the three sites prints it. S4 |
| `blaze_optdefs/src/misc/auth_and_tls_options.rs:463` | `sun/net/idn/Punycode.encode`; `IDN.toASCII` | none | 11.0.33, 25.0.1 | The class moved to `jdk/internal/icu/impl/Punycode.java` in 17; algorithm unchanged, `IDN` methods identical. S4 |
| `blaze_query_engine/src/java_concurrent_hash_map.rs:7` | `ConcurrentHashMap.putVal`, `addCount`, `treeifyBin`, `tableSizeFor`, `initTable`, `tryPresize`; `HashMap`, `HashSet` | "JDK 8 through 21 share it" | 11.0.33, 21.0.9, 25.0.1 | Those methods are identical 11 to 25 (8 differs in form). Text is stale; S4 |
| `blaze_util/src/java_hash_map.rs:183-200, 262` | `HashMap.putMapEntries`, `computeIfAbsent`, `putVal`, `resize`, `treeifyBin`, `hash` | JDK 25 | 11.0.33, 21.0.9, 25.0.1 | All `HashMap` methods identical 21.0.9 to 25.0.1. `computeIfAbsent`, `putVal`, `resize`, `treeifyBin` identical 11 to 25. `presize_for_put_all` uses the JDK 25 sizing. Closed |
| `blaze_sky_top/src/java_result_map_order.rs:403-413`, `blaze_packages/src/attribute/computed_default.rs:903-910`, `blaze_vfs/src/in_memory_fs.rs:209` | `HashMap.putMapEntries`, `newHashMap` | JDK 25 / "JDK 19 and later" | 11.0.33, 25.0.1 | JDK 25 sizing, with measured table lengths in tests. Closed. (These are the correct counterpart of F1.) |
| `blaze_rules/src/genquery/gen_query_output_stream.rs:232`, `blaze_util/src/profiler/json_trace_file_writer.rs:63` | `DeflaterOutputStream.flush`, `deflate`, `write` | none (read from 11) | 11.0.33, 25.0.1 | Identical. Closed |
| `blaze_rules/src/cpp/util.rs:468` | `HashMap` order from a `java` program of unchecked version | none | 11.0.33, 25.0.1 | `new HashMap<>()` with `put`: identical in every version. Closed |
| `blaze_runtime/src/commands/help.rs:1221` | `HashMap` tree bins | OpenJDK 25 | as above | Closed |

Sites that already cite JDK 25 and whose line numbers fit 25.0.1: `blaze_protos/src/jdk.rs`
(10/10), `blaze_remote/src/authandtls/certificate_factory.rs` (X509Factory 5/5, others fit),
`blaze_remote/src/authandtls/google_credentials.rs` (URI 6/6, HttpURLConnection 3/3),
`blaze_vfs/src/stream_open.rs` and `unix_file_system.rs`, `blaze_options/src/line_break_iterator.rs`,
`blaze_query` (`query_command.rs`, `output_formatter.rs`, `xml_output_formatter.rs`). For the
query thread's list I sampled `BufferedOutputStream`, `BufferedWriter`, `StreamEncoder` and
`PrintStream` between 21.0.9 and 25.0.1: the differences are the removal of the internal lock
that 21 had (the bodies of the `impl…` methods moved back into the public methods); nothing that
changes what is written or when.

Other unversioned sites compared and closed (identical 11.0.33 to 25.0.1 in the cited methods):
`PriorityQueue` (sift, offer, poll, heapify: `blaze_collect/src/extrema.rs`,
`blaze_exec/src/exec/stable_sort.rs`), `java.util.logging.Level` (`parse`, `getName`),
`Properties.load0`, `ObjectMethods.makeHashCode` (21 to 25), `CgroupInfo`, and the cgroup
factory and controllers (21 to 25: the files are read directly instead of through a privileged
helper; same parsing).

## ForkJoinPool (`blaze_util/src/concurrent/fork_join_pool.rs`)

The file is not a port of the JDK source; it implements the documented contract and cites JDK 11
for three behaviours. Its comments say the JDK 25 source is "not on this machine"; it is
(25.0.1, `java.base/java/util/concurrent/ForkJoinPool.java`, `ForkJoinTask.java`,
`ForkJoinWorkerThread.java`). Against 25.0.1, and the probe on 25.0.2:

| Behaviour the port cites | JDK 11.0.33 | JDK 25.0.1 | Holds in 25? |
|---|---|---|---|
| A failure of the worker's loop ends the worker through `deregisterWorker`, which cancels the tasks left on its queue, signals for a replacement unless the pool is terminating, and rethrows (`ForkJoinWorkerThread.run`, `ForkJoinPool.deregisterWorker`) | 11: `ForkJoinWorkerThread.java:178-197`, `ForkJoinPool.java:1428-1464` (the citations fit) | `ForkJoinWorkerThread.java:179-201`, `ForkJoinPool.java:1833-1866`: same, with the order "signal, then cancel" | Yes |
| A task given to `execute` that throws ends its worker; the tasks left on its queue are never run; a new worker starts | Yes: the execute adapter rethrows out of the worker (`ForkJoinTask.java:1418-1431`) | **No**: the adapter records the exception and calls the thread's uncaught-exception handler on the worker itself, and the worker goes on (`ForkJoinTask.java:1642-1668`, `1742-1763`, `507-518`) | **No: F6** |
| A worker that takes a task signals when tasks are still queued (`scan`) | Signals when the queue it took from still has a task (`ForkJoinPool.java:1640-1657`) | Signals only when that queue still has a task and either the worker's source queue changed or the task is of the execute/interruptible kind (`ForkJoinPool.java:1975-2033`) | Partly: 25 signals less often for forked tasks. The port signals whenever any task is queued |
| Signal on push | When the queue held 0 or 1 tasks before the push (`ForkJoinPool.java:842-857`) | When the slot before the pushed one is empty, or on a resize (`ForkJoinPool.java:1281-1304`) | Same idea, narrower in 25 |
| Every worker exit signals if work is queued and the pool is not terminating | Yes | Yes | Yes |
| Termination: a shut-down pool with nothing queued or running terminates once its workers are gone; outside `execute` after `shutdown` is rejected with an exception without a message; worker submissions still run | Yes | Yes (`ForkJoinPool.java:2611`, `3502` for the rejection) | Yes |
| Keep-alive 60 s; parallelism limit `0x7fff` | Yes | Yes (`ForkJoinPool.java:1045`, `1081`) | Yes. (Which idle workers time out differs between 11, 25 and the port; that only changes how many threads exist.) |
| "A worker starts each task with its interrupt status clear" (module text, no citation) | No per-task clear; only before parking | Cleared at the start of an execute-kind task (`ForkJoinTask.java:1650`) and before parking (`ForkJoinPool.java:2098`); **not** between forked tasks | **Not for forked tasks: F7** |

Can a difference show in an output, an ordering or a hang?

- Signalling (rows 3 and 4): Blaze wakes or starts workers at least as eagerly as either JDK.
  That changes how many threads are alive and when, never which tasks run. No output, no hang
  from this direction.
- F6 and F7: see the findings.

## Findings

### F1 (S1) Build-info values: `putAll` table size follows JDK 18 and older

`crates/blaze_exec/src/analysis/actions/build_info_file_write_action.rs:128-158`
(`java_hash_map_iteration_order`), used at :55 for the dict passed to the translation callback.

Java (pin): `BuildInfoFileWriteAction.java:99-103` makes `new HashMap<>()` and `putAll`s the
parsed status values; `Dict.immutableCopyOf(values)` at :132 keeps that map's order.

JDK: `HashMap.putMapEntries`. In 11.0.33 the empty map is sized for `size / loadFactor + 1`
truncated; in 21.0.9 and 25.0.1 for the ceiling of `size / loadFactor`. The two give different
table lengths at 3, 6, 12, 24, 48, … entries (8 against 4 for three entries).

The Rust computes `(n / 0.75 + 1.0)` truncated: the old formula. The same tree has the new
formula in three other places, one with a test of table lengths measured on the oracle
(`java_result_map_order.rs:547-569`).

Effect on valid input: the default stable status has exactly three keys. Oracle probe
(25.0.2): a default map filled with `BUILD_EMBED_LABEL`, `BUILD_HOST`, `BUILD_USER`, copied
with `putAll` into an empty map, iterates `BUILD_HOST`, `BUILD_EMBED_LABEL`, `BUILD_USER`.
The Rust model gives `BUILD_EMBED_LABEL`, `BUILD_HOST`, `BUILD_USER` (JDK 11 prints that order
too). So on every build that runs this action for the stable status, the Starlark callback sees
the dict in an order Bazel does not give it. Whether the written file differs depends on the
callback: one that builds its result by iterating its argument produces the substitutions in a
different order (they are applied in order, `BuildInfoFileWriteAction.java:171-174`). I did not
read the callbacks of the rule sets, so I do not claim a differing output file; the dict order
alone is behaviour a Starlark function can observe. No test pins this function against the
oracle.

Fix direction (for the implementer, not done here): size the second table with the shared
`presize_for_put_all` of `blaze_util::java_hash_map`.

### F2 (S1) `URISyntaxException` text: JDK 25 cleans the echoed input

`crates/blaze_bzlmod_model/src/java_uri.rs:14-30` (and every `err(...)` in the parser) and
`crates/blaze_repo_fetch/src/uri.rs:46-59`.

JDK: in 21.0.9 the parser's failures carry the input string unchanged. In 25.0.1
(`java/net/URI.java`, `Parser.fail` both forms and `checkPath`) the input is first passed
through the exception-text filter of `jdk/internal/util/Exceptions.java` (`formatMsg`, lines
230-247, and `trim`, lines 185-208): leading and trailing spaces are removed and every run of
spaces becomes one space; the index is reported only when the security property
`jdk.includeInExceptions` allows host information. The oracle's own
`conf/security/java.security` (line 1309) sets `hostInfoExclSocket`, so the input and the index
are kept, but the space cleaning always applies.

Oracle probe (25.0.2) against JDK 11:

| Input | JDK 25.0.2 message ends with | JDK 11 message ends with |
|---|---|---|
| `http://a.com/b␠␠c` | `at index 14: http://a.com/b c` | `at index 14: http://a.com/b  c` |
| `␠http://a.com/b` | `at index 0: http://a.com/b` | `at index 0:  http://a.com/b` |
| `http://a.com/b␠` | `at index 14: http://a.com/b` | `at index 14: http://a.com/b ` |

Both Rust ports echo the input unchanged. The messages reach the user: `--registry=<url>` and
module mirrors (`index_registry.rs:868, 900`), a registry's `source.json` `url`
(`index_registry.rs:538-543`), the downloader's URLs (`blaze_repo_fetch`). For any URL that is
rejected and contains a leading space, a trailing space or two spaces in a row, Blaze's error
text differs from the oracle's. The tests of `uri.rs` (:575-600) took their expected values
from JDK 25 but have only single inner spaces; the tests of `java_uri.rs` are from JDK 21.

Also changed in 25.0.1 and not checked against the ports (both say they do not validate IPv4 or
IPv6 literals): a dotted-quad host with a part of more than three significant digits is no
longer an error but falls back to a registry name (probe: `http://1.2.3.4444/x` parses).

### F3 (S1, narrow) `URLDecoder.decode`: a sign in a `%` escape

`crates/blaze_bzlmod_model/src/vendor_manager.rs:172-210` (`url_decode_utf8`), Java caller
`VendorManager.java:228-236` (`URLDecoder.decode(url.getPath(), "UTF-8")`, on a path that
`URI.getPath` has already decoded once).

JDK: 21.0.9 reads the two characters after `%` with the general integer parser, which accepts a
leading `+`, and rejects a negative result. 25.0.1 reads them as two hexadecimal digits
(`URLDecoder.java:206-227`). Probe: `%+f` decodes to U+000F on JDK 11 and is an
`IllegalArgumentException` on the oracle's 25.0.2.

The Rust uses `u8::from_str_radix`, which accepts `+`: the JDK 21 behaviour. Reach: vendor mode
and a URL whose once-decoded path contains `%` followed by `+` and a hex digit (for example an
encoded `%25+f`). Narrow, but nothing masks it. In the same function the two panic texts lack
the detail the JDK appends after " pattern - " (in 25: which character is not a hex digit).

### F4 (S2) `Formatter` specifier parsing follows JDK 21's regular expression

`crates/blaze_actions/src/analysis/actions/java_formatter.rs:625-735` (`match_specifier`,
`parse`) and :228-300.

JDK: 21.0.9 finds a specifier with one regular expression (`Formatter.java:2807-2856`). 25.0.1
has a hand-written parser (`Formatter.java:2780-2975`, `3092-3145`). They agree except in one
case: a `t` or `T` that is followed by a character which is not a conversion, after an argument
index, flags, a width or a precision. The regular expression backtracks and takes the `t` as the
conversion; the new parser builds a specifier with no conversion character at all. Probe:
`%5t!`, `%-5T|` and `%1$5t.` give "Conversion = 't'" (or 'T') on JDK 11 and a conversion that is
the NUL character on the oracle's 25.0.2. Everything else I compared is identical between 21.0.9
and 25.0.1: `Flags.parse` and `toString`, `Conversion.isValid` and the other predicates, the
checks, `printString`, `printBoolean`, `printHashCode`, `appendJustified`,
`FormatSpecifier.toString`.

Masking: the only caller is `CustomCommandLine.FormatArg` (`custom_command_line.rs:907-921`);
its format strings are written in rule code, not by users, and a malformed one is a crash in
both. The recorded JDK 25 rows (`java_formatter_jdk25.txt`, 119 rows) pin the rest; none has
this case. The line numbers in the file are those of JDK 21 and fit 25.0.1 in 3 of 38 places.

### F5 (S2) `File("")`: JDK 25 treats the empty path as the current directory

`crates/blaze_shell/src/java_file.rs:150-162` (`exists`, `delete`).

JDK: 25.0.1 `UnixFileSystem.java:36-42` substitutes the current directory for an empty path
before every file-system call (attributes, access, delete, list, …); 21.0.9 passes the empty
path and the calls fail. Probe: `new File("").exists()`, `isDirectory()`, `canWrite()` are true
and `list()` is non-null on the oracle's 25.0.2, all false or null on JDK 11.

The Rust `exists` and `delete` hand the empty path to the system: the JDK 21 answer. Masking:
the callers I read build these files from cgroup mount points and sandbox paths
(`blaze_exec/src/sandbox/cgroups_info.rs:310, 410, 420, 588`), never from an empty string. I
did not read every caller in the nine files that use `JavaFile`; the same change applies to the
`is_directory` and `can_write` helpers there.

### F6 (S2) ForkJoinPool: a throwing `execute` task no longer ends its worker

`crates/blaze_util/src/concurrent/fork_join_pool.rs:26-31` (module text), :562-600
(`run_worker`), and `worker_exit`.

Blaze does what JDK 11 does: the worker ends, the tasks left on its queue are cancelled, a
replacement is started, then the handler is called. On JDK 25 the handler is called on the
worker, which then continues and runs the tasks on its queue. Probe, one worker, a handler that
only records: on 25.0.2 the child the throwing task had forked runs afterwards on the same
worker; on JDK 11 it never runs.

Masking, established: Bazel's pools have no handler of their own (`NamedForkJoinPool.java:35-39`),
so the JVM-wide handler runs, which halts the server; Blaze calls
`handle_uncaught_exception(…, CrashContextKind::Halt)` (:596-599). Whether the queued tasks
would have run is not observable once the process halts. The difference would become a hang
(tasks counted by a visitor and never run) with any handler that returns.

### F7 (S2, masking not established) ForkJoinPool: interrupt status between forked tasks

`crates/blaze_util/src/concurrent/fork_join_pool.rs:23-25` and :666-667: the worker clears its
interrupt status before every task. JDK 25 clears it only at the start of an execute-kind task
and before parking; between forked tasks (`ForkJoinTask.adapt(r).fork()`, what
`ForkJoinQuiescingExecutor` uses) it is kept. Probe on 25.0.2: a forked task that interrupts its
own thread leaves the next forked task on that worker interrupted; a later `execute` task
starts clear. JDK 11 does not clear between tasks either, so this is not version skew; it
matches neither source. I list it because the brief asked which cited pool behaviours hold.

Possible effect: after Bazel interrupts its worker threads (`AbstractQueueVisitor.java:647`), a
forked task that starts later on such a worker sees the interrupt in Java and not in Blaze.
`WrappedRunnable.run` returns early when new actions are blocked (:429), which covers the cases
I traced, but I did not review the engine, so the masking is not established. This is for the
engine's reviewer.

### F8 (S2) `ThreadPoolExecutor` argument errors have messages in JDK 25

`crates/blaze_remote/src/util/thread_pool_executor.rs:16, 41, 61, 115, 140` panic with the bare
class name. 25.0.1 gives each case a message (constructor, `setCorePoolSize`,
`setMaximumPoolSize`); 21.0.9 had none. Masking, established: the arguments are constants of
Bazel's own code and the text is that of a crash. Also identical otherwise: `execute`,
`shutdown` (25 only drops the security check).

### F9 (S4) Stale citations with identical or pinned behaviour

1. `fork_join_pool.rs:566-568, 627-628, 764-765`: "JDK 11 src.zip … the oracle's JDK is 25.0.2,
   source not on this machine". 25.0.1 is on disk; line references for 25.0.1 are in the table
   above.
2. `jdk_server_cert_verifier.rs:521, 567, 601, 678, 685, 714`: JDK 11 line references.
   `DerInputBuffer.java` does not exist from 17 on. `HostnameChecker.isMatched` for TLS no
   longer uses `matchAllWildcards` (removed); 25.0.1 uses the leftmost-label wildcard rule for
   TLS as for LDAP. The port matches no wildcard at all (declared stricter deviation, fixture
   `direct_wildcard`), and its DER strictness is declared against JDK 25 with fixtures recorded
   on 25.0.2, so nothing changes; the comment at :707-710 names the removed method.
3. `java_formatter.rs:5-8` and all 38 line numbers: JDK 21 lines.
4. `java_process.rs:1, 100, 134, 164, 444, 698, 729, 743`, `java_file.rs:14, 47`: "(JDK 21)".
5. `file_write_action.rs:471`: "(JDK 21 source)".
6. `build_event_context.rs:73`: "(JDK 21)".
7. `text_format.rs:106, 1874, 1912`: "(JDK 21)".
8. `java_uri.rs:251`: expected values "of a JDK 21" (beyond F2, the rows hold on 25).
9. `index_registry.rs:944`: probe on JDK 21.
10. `test_xml_output_parser.rs:379`, `resource_converter.rs:353`, `text_format.rs:2072`:
    `FloatingDecimal.parseHexString`, a method that 25 no longer has; the first also describes
    the removed regular expression.
11. `auth_and_tls_options.rs:463`: `sun/net/idn/Punycode.java`, moved to
    `jdk/internal/icu/impl/Punycode.java`.
12. `java_concurrent_hash_map.rs:7`: "JDK 8 through 21 share it".
13. `xml_stream_reader.rs` (the `XMLDocumentScannerImpl` line reference fits 11 to 21 and not
    25.0.1; the parser's expected values are recorded from the oracle).
14. `jdk_http_auth.rs:224-225`: lines 199 and 209 of `AuthenticationHeader.java` "(JDK 25.0.1)"
    are the Negotiate and Kerberos blocks inside the method, not its start; correct version,
    fine as a reference.

### Counts

| Rank | Count | Findings |
|---|---|---|
| S1 | 3 | F1, F2, F3 |
| S2 | 5 | F4, F5, F6, F7, F8 (masking established for F4, F6, F8; partly for F5; not for F7) |
| S3 | 0 | |
| S4 | 14 | F9, items 1 to 14 |

## Not covered

- JDK native code, which no `src.zip` holds: `childproc.c` and `ProcessImpl_md.c` (the child
  side of `java_process.rs`, its `errno` reporting and error texts), `io_util_md.c`, HotSpot's
  cgroup code and thread dump, the zlib the JDK links.
- The difference between 25.0.1 (source) and 25.0.2 (oracle), except for the six behaviours
  probed.
- `blaze_util/src/java_regex` (cites 25.0.2 throughout; not re-verified), the Unicode and
  normalisation tables, `line_break_iterator`.
- `certificate_factory.rs`, the `HttpURLConnection` family (`http_connector.rs`,
  `socket_transport.rs`, `jdk_http_auth.rs`), the Xerces and Xalan ports: only the line-number
  fit and the method table, no reading of the Rust against the Java.
- The 363 method rows that are identical between 21.0.9 and 25.0.1 but differ between 11 or 17
  and 25 in about 130 cases: they matter only for a port written from 11 or 17. I checked the
  ones the brief and the query thread's list name (the pool, the certificate verifier, Deflater
  flush, `computeIfAbsent`, `putMapEntries`, `HashSet(Collection)`); for the rest the Rust was
  not read. The rows are in `methtab-out.txt`.
- Rows that differ between 21.0.9 and 25.0.1 and that I closed from the diff alone, without
  reading the Rust: `LocalDate`, `LocalTime`, `LocalDateTime.toString` (the formatting moved to
  a shared helper), `BigDecimal.layoutChars`, `URLEncoder.encode`, `Long.parseUnsignedLong`
  (new messages for a bad radix; the port's values are from an oracle probe),
  `UnixPath.normalizeAndCheck`, `FileTreeWalker.visit`, `Thread.sleep`.
- `HashSet(Collection)` changed its initial capacity between 11 and 25. The two forms give the
  same table length for every size and the same order without tree bins; I found no port that
  models the old form, but I searched by comment text only.
- The engine apart from the pool behaviours named in the brief.

## Verdict

**STOP**, bound to the working tree read between Sun Dec 13 09:57:15 MST 2026 and Sun Dec 13
10:09:42 MST 2026, HEAD `f13d9312` at the start and `1f5b837b` at the end (the finding files
are the same in both).

Blocking:

- **F1** (S1): `build_info_file_write_action.rs:142-145`, the `putAll` table size.
- **F2** (S1): `java_uri.rs` and `repo_fetch/src/uri.rs`, the input echoed in
  `URISyntaxException` messages.
- **F3** (S1, narrow): `vendor_manager.rs:186-199`, a signed `%` escape.
- **F7** (S2, masking not established): interrupt status between forked tasks; to be shown
  masked by the engine's reviewer or fixed.

Not blocking: F4, F6, F8 (S2, masked), F5 (S2, masked for the callers read), F9 (S4).
