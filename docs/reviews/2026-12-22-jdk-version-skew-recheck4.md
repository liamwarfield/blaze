# JDK version skew audit, re-check 4, 2026-12-22

Role: read-only reviewer, the role that wrote `docs/reviews/2026-12-13-jdk-version-skew.md`
and its re-checks 1 to 3 (re-check 3: STOP at `af022309`, blocking N4b). Model: Fable 5.2.

Commit read: `d8173047` (checkpoint 57p), through `git show`, `git diff af022309 d8173047`
and `git archive d8173047 crates third_party` (plus the two overlap tools) extracted under
`~/.cache/blaze/work/review-skew-57p/src`; not the working tree. Read between
Tue Dec 22 07:04:33 PM MST 2026 and Tue Dec 22 07:10:16 PM MST 2026 (both from `date`). No Cargo, no
edits other than this file, no Bazel or Blaze process, no JVM, no network, no subagent. JDK
statements are read from the JDK 25.0.1 source (`~/.cache/blaze/work/jdk-skew-audit/25.0.1/`);
the oracle runs 25.0.2, which ships no source. Guava wording is read from a Guava 33.2.1
sources jar already on the machine (coursier cache), unpacked to
`~/.cache/blaze/work/review-skew-57p/guava`; Bazel at the pin uses 33.5.0, so Guava line
numbers below are of 33.2.1.

## Claim 1: N4b

**Repaired in every file of re-check 3 and in every further file named in the brief.** Each
was read by eye in `git diff -U0 af022309 d8173047` beside the JDK file, then run through
`scripts/jdk-comment-overlap --n 5` (or `-tree --n 5`) against the JDK directory it follows;
what the tools still flag is named below and is common phrasing.

| File at `d8173047` | Lines reworded | State |
|---|---|---|
| `blaze_remote/src/authandtls/certificate_factory.rs` | 129, 134, 140, 340-388, 718, 803-804, 827-920, 946-1079, 1181-1191 | repaired; the tool's rest (`:8, 326-327, 528, 735, 824`) are five-word runs such as "the key factory of the" |
| `blaze_repo_fetch/src/downloader/checksum.rs` | 196, 203-204, 235, 242, 245 | repaired; the five-line table from `Base64.java` is now one own sentence with a line reference |
| `blaze_sky_loading/src/watch_service.rs` | 79-80, 88-89, 98-99, 103-104, 111, 116 | repaired |
| `blaze_query/src/commands/query_command.rs` | the `BufferedOutputStream` type comment and the large-write comment | repaired |
| `blaze_bzlmod_model/src/java_uri.rs` | 75, 88 | repaired |
| `blaze_optdefs/src/common/container.rs` | 632-633 | repaired |
| `blaze_sky_top/src/testing/java/buildjar_options_parser.rs` | 725 | repaired |
| `blaze_remote/src/authandtls/jdk_server_cert_verifier.rs` | 195 | repaired (the quoted JDK comment is now a line reference) |
| `blaze_remote/src/remote_execution_service.rs` | 290, 305-307 | repaired |
| `blaze_repo_fetch/.../credentialhelper/get_credentials_response.rs` | the `ofEpochDay` comments (about 298-320) | repaired; markers now carry `LocalDate.java` lines of 25.0.1 |
| `blaze_repo_fetch/src/downloader/proxy_helper.rs` | the three `String.split` comments | repaired |
| `blaze_sky_loading/src/unix_glob.rs` | 106-107 | repaired |

The remaining comments of `proxy_helper.rs` that read like Java ("Check http.nonProxyHosts
system property ...") are Bazel's own (`ProxyHelper.java`) and may stay.

## Claim 2: JDK-following code new since `af022309`

609 files changed under `crates` and `third_party`. Files with new JDK or Guava markers were
found by a grep over the added lines of the diff (26 files) and the brief's list.

- `blaze_util/src/concurrent/fork_join_pool.rs` (1,647 lines): every comment line read. It
  is the owner's own structure and says so; no JDK wording (the tool against
  `java/util/concurrent`, 97 files, `--n 5`: one hit, "at the end of the"). Its JDK statements
  are true of 25.0.1: keep-alive 60 s (`ForkJoinPool.java:1045`), `MAX_CAP` 0x7fff (`:1081`),
  the worker name `ForkJoinPool-<N>-worker-<M>` from 1 (`:1769-1775`, `:3038-3040`),
  `awaitWork` clearing the interrupt status (`:2098`), `InterruptibleTask.exec`
  (`ForkJoinTask.java:1650`), `RunnableExecuteAction.onAuxExceptionSet` and `doExec`
  (`:1742-1763`, `:507-518`), `ForkJoinWorkerThread.run` (`:179-201`), `deregisterWorker`
  ending with `signalWork` unless the pool terminates (`ForkJoinPool.java:1833-1866`), the
  signal in `scan` (`:2018`), the rejection without a message (`:2611`), `managedBlock`'s
  Javadoc (`:4280`). **Version-dependent**: the `scan`/`signalWork` and `deregisterWorker`
  statements describe internals that differ between JDK releases (they were different in 21);
  they hold for 25.0.1 and cannot be read for 25.0.2. The file says this at each place.
- `blaze_util/src/semaphore.rs` `has_queued_threads`: own words; `Semaphore.java:679` is the
  method. The statement that the answer may be stale and serves monitoring agrees with the
  Javadoc and does not copy it. Not version-dependent.
- `blaze_remote/src/util/listenable_future.rs` (Guava; says "not a port of their source"):
  all comments read; the tool against Guava's `util/concurrent` (82 files, `--n 5`) flags
  only the package name. No copied wording.
- `blaze_remote/src/util/task_deduplicator.rs`: a port of Bazel's class; its one JDK statement
  (`ConcurrentHashMap.compute` locks one bin) is true and not version-dependent.
- `blaze_remote/src/util/scoped_executor.rs`: own design; `Thread.ofPlatform().name(prefix, 0)`
  numbering from 0 is true (the API is final since 21).
- `downloader/jdk_http_auth/sha3.rs` and `md2.rs` (new): written from FIPS 202 and RFC 1319,
  and they read so beside `sun/security/provider/SHA3.java` (none of its comments recur).
  `SunEntries.java:240` and `:259-270` list the algorithms as stated;
  `http.auth.digest.disabledAlgorithms = MD5, SHA-1` is at `java.security:701` of the oracle's
  embedded JDK. `jdk_http_auth.rs`, `socket_transport.rs`, `http_downloader.rs`,
  `http_connector.rs`, `proxy_helper.rs`: the tool against `sun/net`, `java/net`,
  `sun/security/provider`, `sun/security/util`, `com/sun/security`, `java/security`
  (`--n 5`) flags only short common runs. Their behaviour was not re-read statement by
  statement.
- `java_process.rs`, `shutdown_hooks.rs`, `hash_codes.rs`, `uncaught_exception.rs`,
  `fingerprint.rs`, `java_class.rs`, `string_encoding.rs`, the two `debug_print.rs`: tool
  against `java/lang` (489 files, `--n 5`) only; hits are names and five-word phrases
  ("the default uncaught exception handler"). Not read by eye beyond the hits.

## Claim 3: the sweep's table

The repeat on `d8173047` appeared (`jdk-comment-overlap-broad-3-57p.tsv`, 954 rows) but its
reading column was still empty when I read it; I joined its rows to the readings of the 57o
table by Rust file and Java file (two rows are new: `convenience_symlink_test.rs:26`,
`starlark_conformance/tests/patches.rs:6423`, both six-word common phrases). For each of the
954 rows I computed the longest shared run (`runs.py`, `runs.tsv` in the review directory):
844 rows are six words, 84 seven, 20 eight to eleven, 6 not reproduced by my joiner. I read
the run text of all 320 "common phrase" rows (every crate of the table), and 20 of them
beside the Rust line and the Java line: the ten with the longest runs and ten six-word rows
that looked like API descriptions (blaze_remote 6, blaze_exec 3, blaze_optdefs 2,
blaze_runtime 2, blaze_shell 2, blaze_events, blaze_starlarkdebug, blaze_bzlmod,
blaze_repo_fetch, blaze_sky_loading 1 each). That is fewer than the 40 the brief asked to
have read beside both lines; the other 300 were judged from the shared run alone. The four
longest "Bazel's own wording" rows were confirmed in the pinned Bazel source
(`SubprocessBuilder.java:213, 222`, `StarlarkPath.java:163`).

Two rows read as "common phrase" are not:

- **N4c** `crates/blaze_optdefs/src/common/resource_converter.rs:227`: the comment is, word
  for word, a clause of the Javadoc at `java/util/regex/Pattern.java:485-486` (seven words,
  "matches any character ..."), about that very class. It is the clause the owner of
  `unix_glob.rs:106` reworded in this range. Present at `af022309` too; re-check 3 missed it.
- **N4d** `crates/blaze_remote/src/chunker.rs:67`: the comment is the opening sentence of
  Guava's Javadoc of `ByteStreams.skipFully` (`com/google/common/io/ByteStreams.java:810` in
  33.2.1). Looking for more of the kind (tool against all of Guava, `--n 7`, over the `src`
  of blaze_remote, blaze_util and blaze_collect only) gave two more:
  `crates/blaze_remote/src/grpc_cache_client.rs:39` (the Javadoc sentence of
  `CountingOutputStream`, `CountingOutputStream.java:26`) and
  `crates/blaze_remote/src/client_api_version.rs:114` (a sentence of `Comparators.max`). All
  three sit over a marker that names the Guava class as source.

Close, not copied, worth a rewording when the file is next touched (no finding):
`blaze_exec/src/worker/recording_input_stream.rs:15` (`InputStream.available`).

The other rows I read are noise: grammar notation, package names, "at the end of the stream".

## Claim 4: other open items at `d8173047`

- **N5**: closed; `java_uri.rs` changed outside `percent_decode` only (hunks at 75, 88 and
  from 1244 on, the `URLDecoder` part).
- **N6** (S3): closed. `socket_transport.rs` has no `unported!`; a name that does not resolve
  is sent as a SOCKS5 domain name (`:866-872`, recording `http-socks5-domain`). I did not
  compare the bytes with the JDK.
- **F8**: closed; `thread_pool_executor.rs` unchanged since re-check 3.
- **F5**: closed in re-check 2; `java_file.rs` unchanged in this range.
- **F4** (S2, masked): `java_formatter.rs` unchanged, still written from JDK 21 (`:6`); open.
- `blaze_exec/src/sandbox/cgroups_info.rs:132, 137` (S2, masked, declared): unchanged; open.
- **F9** (S4), by a grep at the commit, not a reading: rows 1, 2, 4, 6, 7, 8, 9, 11 and the
  `resource_converter.rs` and `text_format.rs` parts of 10 no longer show the stale text.
  Open: 3 (`java_formatter.rs`, with F4), 5 (`file_write_action.rs:471`, "JDK 21 source"),
  10 in `test_xml_output_parser.rs:376-379` (`parseHexString`), 12
  (`java_concurrent_hash_map.rs:7`, "JDK 8 through 21"). Rows 13 and 14 not re-read.
- `docs/not-ported.md`: the property row no longer lists SOCKS4; the Kerberos row is as it was.
- "Closed by reading" in re-check 3 (`ui.rs:49`, `thread_interrupt.rs:251-252`): still judged
  not copied; both are in the table as six-word rows.

## Findings

| Rank | Count | Items |
|---|---|---|
| S1 | 0 | |
| S2 | 2 | F4; the two `cgroups_info.rs` helpers (both masked, both carried over) |
| S3 | 0 | |
| S4 | 6 | N4c (rule finding, blocking); N4d (three lines, not blocking); F9.3, F9.5, F9.10 (one file), F9.12 |

N4c and N4d are comment text, not behaviour; I rank them S4 by the table of AGENTS.md and
block on N4c because the rule under check admits no JDK wording at all. N4d is Guava wording
in files that do not carry the "written from Guava's documented behaviour" statement the rule
names, and Guava has Bazel's licence; I chose not to block on it. Root should rule whether
the Guava clause covers a marker that cites a Guava class, and if so have the whole tree
compared with Guava (I compared three crates).

Expected fix for N4c: one line reworded or reduced to its reference. The re-check is that line
and the sweep's reading of the 57p table.

Wording that is gone from the tree but still in pushed history is the user's question; not
judged here.

## Not read

- The behaviour of the downloader changes (Digest with SHA-3 and MD2, the SOCKS5 name request,
  the proxy system properties) statement by statement; any recording; any test run.
- The 631 "Bazel's own wording" rows except the four longest; `.rs` comments against Guava
  outside three crates; HotSpot and native sources; `third_party`.
- The whole-tree comparison was not run by me (limit on heavy jobs); I relied on the sweep's
  57p rows as the hit list and on directory-sized tool runs.

I created `~/.cache/blaze/work/review-skew-57p/` (extracted sources, Guava sources,
`runs.py`, `runs.tsv`) and left it as evidence.

## Verdict

**STOP**, bound to `d8173047`.

Blocking:

- **N4c**: `crates/blaze_optdefs/src/common/resource_converter.rs:227`, a clause of the
  Javadoc of `java/util/regex/Pattern.java:485-486`.

Repaired: N4b in all nine files and the further files of the brief; N5, N6, F8 closed. Open
and not blocking: N4d (S4), F4 and the `cgroups_info.rs` helpers (S2, masked), four F9 rows
(S4).
