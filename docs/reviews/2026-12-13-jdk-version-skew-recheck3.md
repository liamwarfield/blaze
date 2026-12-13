# JDK version skew audit, re-check 3, 2026-12-13

Role: read-only reviewer, the role that wrote `docs/reviews/2026-12-13-jdk-version-skew.md`
and its re-checks 1 and 2 (re-check 2: STOP at `f16ce89e`, blocking N4). Model: Fable 5.2.

Commit read: `af022309` (checkpoint 57k; code in its parent `2c8eca08`), through
`git show`, `git diff f16ce89e af022309` and `git archive af022309 <paths>` extracted under
`~/.cache/blaze/work/review-skew-57k/`; not the working tree. Read between
Sun Dec 13 02:48:50 PM MST 2026 and Sun Dec 13 02:54:09 PM MST 2026 (both from `date`). No Cargo, no edits other than
this file, no Bazel or Blaze process, no JVM, no network. JDK statements are read from the JDK
25.0.1 source (`~/.cache/blaze/work/jdk-skew-audit/25.0.1/`); the oracle runs 25.0.2.

## Claim 1: N4 (JDK comment text in the repository)

**The three files of N4 are repaired; the rule finding is open in other files. Blocking.**

Repaired, by reading:

- `crates/blaze_bzlmod_model/src/java_uri.rs:320-990` (the parser): I read every comment line
  beside the comments of `java/net/URI.java:2990-3725`. Each is now a line reference or the
  owner's own sentence; the JDK's grammar block is replaced by a reference (`:880-881`).
- `crates/blaze_shell/src/java_file.rs:51` and
  `crates/blaze_build_config/tests/consistency_test.rs:19-24` and the method comments: reworded.
- `xml_stream_reader.rs` (the two lines of the sweep's table), `java_formatter.rs`,
  `java_process.rs`, `thread_pool_executor.rs:134-135`: reworded in this range.
- New files no earlier round read: `downloader/jdk_http_auth.rs` (NTLM, `:870-1300` read by
  eye beside `com/sun/security/ntlm/Client.java` and `NTLM.java`), `jdk_http_auth/md4.rs`,
  `socket_transport.rs`, `blaze_remote/src/util/thread_pool_executor.rs`: no copied wording.
  `scripts/jdk-comment-overlap --n 4` against `java/net`, `sun/net`, `com/sun/security`,
  `sun/security/provider` and `java/util/concurrent` flags only common phrases and names.
- The sweep's rerun reproduced on the commit (66 files, `--n 5`): 25 lines, the table's 27
  less the two `xml_stream_reader.rs` lines. Same reading as the sweep's: noise.

The two lines I was asked to judge:

- `crates/blaze_events/src/ui.rs:49`: **not JDK wording.** The sentence opens as Bazel's own
  comment does (`clock/Clock.java:28`, "Returns the current time in nanoseconds"); the shared
  run with `System.java:323` is that common opening. Bazel's wording may stay. No repair owed.
- `crates/blaze_util/src/thread_interrupt.rs:251-252`: **not copied.** The only shared runs
  are "the current thread is interrupted" and the like (`Thread.java:580`,
  `ExecutorService.java:196`); the sentence is the owner's. No repair owed under the rule.

### N4b (rule finding; blocking) JDK comments in files the sweep's map does not hold

The sweep compared each of its 66 files only with the JDK files that file cites. At the commit
151 more `.rs` files cite JDK source (`~/.cache/blaze/work/review-skew-57k/unmapped.txt`). I
compared them, and the 66 again, with the comment text of every file of the 25.0.1 extract
(6-word runs; `broad-out.txt`, 149 lines, and `broad-mapped-out.txt`, 56 lines, in the same
directory), read the hits, and confirmed these against the JDK lines. All are in the working
tree too (grep at the end time above). About 40 lines:

| Rust file and lines at `af022309` | JDK 25.0.1 comment at |
|---|---|
| `crates/blaze_remote/src/authandtls/certificate_factory.rs:129, 135-136, 142, 829, 861, 886` | `sun/security/provider/X509Factory.java` (:446, :550 and near) |
| same file `:968, 981, 997, 1013, 1026, 1039, 1067, 1081` | `sun/security/util/Pem.java:191, 201, 220, 250` and near |
| same file `:342`, `:720`, `:805`, `:1183` | `X509CertInfo.java`, `URIName.java`, `X509CRLImpl.java`, `java/util/Base64.java:864` |
| `crates/blaze_repo_fetch/src/downloader/checksum.rs:204-207, 238, 248` | `java/util/Base64.java:836` and near, `:864`, `:875` |
| `crates/blaze_sky_loading/src/watch_service.rs:79, 88-89, 98, 103` | `sun/nio/fs/AbstractWatchKey.java:131-132, 143, 153, 159` |
| `crates/blaze_query/src/commands/query_command.rs:654-655` (and the line after) | `java/io/BufferedOutputStream.java:179-181` |
| `crates/blaze_bzlmod_model/src/java_uri.rs:75, 88` (`exceptions_trim`) | `jdk/internal/util/Exceptions.java:191, 204` |
| `crates/blaze_optdefs/src/common/container.rs:632` | `jdk/internal/platform/CgroupMetrics.java:132-133` |
| `crates/blaze_sky_top/src/testing/java/buildjar_options_parser.rs:725` | `java/lang/Integer.java:555` |
| `crates/blaze_remote/src/authandtls/jdk_server_cert_verifier.rs:195` (a JDK comment in quotes) | `sun/security/ssl/Utilities.java:105` |
| `crates/blaze_remote/src/remote_execution_service.rs:290` (a Javadoc clause) | `java/util/concurrent/ExecutorService.java`, `shutdown` |

Not behaviour. I block on it for the reason re-check 2 gave: the rule is in force, and the
claim under check ("every file that follows JDK source") does not hold. `java_uri.rs:75, 88`
are in a file N4 named; re-check 2 did not read that part and I own that miss. `container.rs`
is in the sweep's map, but `CgroupMetrics.java` is not among the JDK files it was compared with.

Expected fix: reword or reduce each line to its reference. Then run the comparison against the
whole extract, not per cited file, over every `.rs` file (not only those that cite the JDK);
my pass covered 217 files and is word runs only. The tool as committed takes the Java files as
arguments, so it can do this already; only the file lists were narrow.

History (first copy at `e9959782`) is the user's question; not judged here.

## Claim 2: N5

**Repaired.** `java_uri.rs:284-315` `percent_decode(s, ignore_percent_in_brackets)` follows
`URI.java:2919-2975`: the bracket state is updated before the `%` test, `]` closes only an
open bracket, an escape run is decoded as one UTF-8 run. `get_scheme_specific_part`,
`get_user_info`, `get_path` pass `true` (`URI.java:1278, 1345, 1433`), `get_query` and
`get_fragment` pass `false` (`:1464, :1495`); there is no decoded-authority getter. The test
`decoded_getters_keep_escapes_between_brackets_except_query_and_fragment` (`:1422`) has the
eight rows of `~/.cache/blaze/work/server-5/n5/out.txt` (`java.runtime.version=25.0.2+10-LTS`);
I compared all eight; equal. The first five rows fail on the code of `f16ce89e`.

## Claim 3: F8, F9, the not-ported rows

- **F8: repaired.** `blaze_remote/src/util/thread_pool_executor.rs:58-70, 97-99, 125-130,
  152-160`: the four messages and their order equal `ThreadPoolExecutor.java:1254-1261,
  1504-1507, 1610-1611, 1632-1635`. The negative-size and negative-keep-alive branches cannot
  be reached with `usize` and `Duration`. Four tests carry the JDK texts.
- **F9.2: repaired.** `jdk_server_cert_verifier.rs` cites 25.0.1 lines; the removed
  `DerInputBuffer` reference now names `DerValue.getBigIntegerInternal`.
- F9.12 (`java_concurrent_hash_map.rs:7`, "JDK 8 through 21 share it"): unchanged; open, S4.
  The other F9 rows were not re-read.
- F4 (S2, masked): `java_formatter.rs` changed in comments only; open.
- `crates/blaze_exec/src/sandbox/cgroups_info.rs:132, 137` (`is_directory`, `can_write` with
  the empty path): unchanged; open, S2, masked, declared.

Rows of `docs/not-ported.md` dated 2026-12-13 that concern the JDK:

- **"JDK networking paths selected only by a JVM system property"**: the row hides nothing
  reachable without a property, for what it names. `ntlm.version` is read by
  `System.getProperty` alone (`NTLMAuthentication.java:141`).
  `http.auth.digest.reEnabledAlgorithms` and `socksProxyVersion` go through `NetProperties`
  (`DigestAuthentication.java:114`, `DefaultProxySelector.java:101`), which also reads
  `conf/net.properties`; the oracle's embedded JDK sets neither there (six keys, read from
  the install base). Bazel's `Proxy.Type.SOCKS` proxy is not a `SocksProxy`, so
  `SocksSocketImpl.useV4` (`:71-76`) depends on the property only. The SOCKS4 item is known
  to be out of date (ported after the commit); the row should be corrected.
- **N6 (S3, honest; not blocking)**, next to that row and not covered by it:
  `socket_transport.rs:811` and `:828` are `unported!` for a target name that does not resolve
  locally, after a SOCKS proxy that does not answer as SOCKS5 and for the SOCKS5 domain-name
  request. Both are reachable with no property: `https_proxy=socks5://…` and a host only the
  proxy can resolve, which is an ordinary use of a SOCKS proxy. Marked loudly, so S3; it wants
  a port (an untracked recording `http-socks5-domain` in the tree suggests one is under way).
- **"JDK GSS/Kerberos proxy authentication"**: reachable without a property (a Kerberos
  configuration and ticket on the machine); the row says so itself and names root's ruling and
  the user's right to reverse it. Declared, not hidden; nothing to add.

## Not read

- The behaviour of the NTLM, Digest and SOCKS ports against the JDK statement by statement
  (only comments, the property gates and the two `unported!` sites); the proxy recordings and
  `proxy_authentication_test.rs`.
- `.rs` files that cite no JDK path or version (my pass took 217 files by a grep for such
  citations); HotSpot and JDK native sources, which the extract does not hold; the 21.0.9
  counterparts.
- Most of the 205 word-run hits were judged from the shared run and its source file alone.
- No test was run and no probe made.

I created `~/.cache/blaze/work/review-skew-57k/` (extracted sources, two inline scripts, their
outputs) and left it as evidence.

## Verdict

**STOP**, bound to `af022309`.

Blocking:

- **N4b**: JDK comment text remains in `certificate_factory.rs`, `checksum.rs`,
  `watch_service.rs`, `query_command.rs`, `java_uri.rs:75, 88`, `container.rs:632`,
  `buildjar_options_parser.rs:725`, `jdk_server_cert_verifier.rs:195` and
  `remote_execution_service.rs:290` (table above).

Repaired: N4 in its three named files, N5, F8, F9.2. Judged not copied: `ui.rs:49`,
`thread_interrupt.rs:251-252`. Open and not blocking: N6 (S3), F4 and the two
`cgroups_info.rs` helpers (S2, masked), F9.12 and the unread F9 rows (S4).
